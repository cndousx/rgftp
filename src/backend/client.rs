use super::messages::{BackendEvent, HostKeyDecision};
use crate::model::{AuthMethod, ConnectionProfile, KnownHost, KnownHosts};
use crate::util::expand_tilde;
use async_channel::Sender;
use russh_sftp::client::SftpSession;
use std::sync::Arc;

pub(crate) struct Client {
    // Dropped before the SSH session so the SFTP channel shuts down first.
    pub(crate) sftp: SftpSession,
    pub(crate) session: russh::client::Handle<ClientHandler>,
}

pub(crate) struct ClientHandler {
    pub(crate) profile_id: String,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) events: Sender<BackendEvent>,
    pub(crate) request_id: u64,
    /// Consumed by the single `check_server_key` call of the initial key
    /// exchange, then resolved with the user's answer.
    pub(crate) decision: Option<tokio::sync::oneshot::Receiver<HostKeyDecision>>,
}

impl russh::client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let public_key = server_public_key.public_key();
        let key_type = public_key.algorithm().as_str().to_string();
        let public_key_openssh = public_key.to_openssh().unwrap_or_default();
        let fingerprint = public_key
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string();

        let mut known_hosts = KnownHosts::load();
        let stored = known_hosts.find(&self.host, self.port, &key_type);
        if let Some(stored) = stored
            && stored.public_key.trim() == public_key_openssh.trim()
        {
            return Ok(true);
        }

        let previous_fingerprint = stored.map(|entry| entry.fingerprint.clone());
        let _ = self
            .events
            .send(BackendEvent::HostKeyVerification {
                profile_id: self.profile_id.clone(),
                request_id: self.request_id,
                host: self.host.clone(),
                port: self.port,
                key_type: key_type.clone(),
                fingerprint: fingerprint.clone(),
                previous_fingerprint,
            })
            .await;

        let Some(decision) = self.decision.take() else {
            return Ok(false);
        };
        let Ok(decision) = decision.await else {
            return Ok(false);
        };

        match decision {
            HostKeyDecision::Trust { remember } => {
                if remember {
                    known_hosts.upsert(KnownHost {
                        host: self.host.clone(),
                        port: self.port,
                        key_type,
                        public_key: public_key_openssh,
                        fingerprint,
                    });
                    known_hosts.save();
                }
                Ok(true)
            }
            HostKeyDecision::Reject => Ok(false),
        }
    }
}

/// Adds an actionable hint to the low-level reason for a failed connection.
pub(crate) fn describe_connect_error(error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    let hint = if lower.contains("connection refused") || lower.contains("os error 10061") {
        Some("服务器拒绝连接，请检查端口是否正确，或确认 SSH 服务已启动")
    } else if lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("os error 10060")
    {
        Some("连接超时，请检查网络和防火墙设置")
    } else if lower.contains("os error 11001")
        || lower.contains("failed to lookup address")
        || lower.contains("no such host")
        || lower.contains("name or service not known")
    {
        Some("无法解析主机地址，请检查主机名是否正确")
    } else if lower.contains("unreachable")
        || lower.contains("os error 10051")
        || lower.contains("os error 10065")
    {
        Some("无法访问服务器，请检查网络连接")
    } else if lower.contains("reset by peer") || lower.contains("os error 10054") {
        Some("连接被服务器重置")
    } else if lower.contains("unknown server key") || lower.contains("unknown key") {
        Some("未信任服务器主机密钥，连接已取消")
    } else {
        None
    };

    match hint {
        Some(hint) => format!("{hint}（{error}）"),
        None => error.to_string(),
    }
}

pub(crate) async fn connect_client(
    profile: &ConnectionProfile,
    handler: ClientHandler,
) -> Result<Client, String> {
    let config = Arc::new(russh::client::Config {
        // Detect half-open connections too: without keepalives a dropped
        // network path can go unnoticed until the next SFTP request.
        keepalive_interval: Some(std::time::Duration::from_secs(30)),
        keepalive_max: 3,
        ..Default::default()
    });
    let mut session =
        russh::client::connect(config, (profile.host.as_str(), profile.port), handler)
            .await
            .map_err(|error| describe_connect_error(&error.to_string()))?;

    let authenticated = match &profile.auth {
        AuthMethod::Password { password } => session
            .authenticate_password(profile.username.clone(), password.clone())
            .await
            .map_err(|error| format!("密码认证失败：{error}"))?,
        AuthMethod::PrivateKey { path, passphrase } => {
            let key_path = expand_tilde(path);
            let passphrase = if passphrase.is_empty() {
                None
            } else {
                Some(passphrase.as_str())
            };
            let key = russh::keys::load_secret_key(&key_path, passphrase)
                .map_err(|error| format!("读取私钥失败：{error}"))?;
            let rsa_hash = session
                .best_supported_rsa_hash()
                .await
                .map_err(|error| format!("公钥认证失败：{error}"))?
                .flatten();
            let key = russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key), rsa_hash);
            session
                .authenticate_publickey(profile.username.clone(), key)
                .await
                .map_err(|error| format!("公钥认证失败：{error}"))?
        }
    };

    if !authenticated.success() {
        return Err("认证失败，请检查用户名、密码或私钥".to_string());
    }

    let channel = session
        .channel_open_session()
        .await
        .map_err(|error| format!("打开 SSH 通道失败：{error}"))?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|error| format!("服务器不支持 SFTP：{error}"))?;

    let sftp = SftpSession::new(channel.into_stream())
        .await
        .map_err(|error| format!("初始化 SFTP 会话失败：{error}"))?;

    Ok(Client { sftp, session })
}
