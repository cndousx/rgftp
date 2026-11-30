use crate::model::{ConnectionProfile, FileEntry};
use russh_sftp::protocol::FileAttributes;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
}

impl Direction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Upload => "上传",
            Self::Download => "下载",
        }
    }
}

#[derive(Clone, Debug)]
pub enum BackendEvent {
    Connected {
        profile_id: String,
        home: String,
    },
    ConnectFailed {
        profile_id: String,
        error: String,
    },
    /// 服务器出示了未知或已更改的主机密钥。
    ///
    /// 工作线程在 SSH 握手继续之前会等待 [`HostKeyDecision`]，因此 UI 必须始终回答此请求。
    HostKeyVerification {
        profile_id: String,
        request_id: u64,
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
        /// 密钥发生变化时，先前受信任密钥的指纹。
        previous_fingerprint: Option<String>,
    },
    Listed {
        session_id: String,
        path: String,
        entries: Vec<FileEntry>,
        /// 当请求的路径是文件时设置，此时 `path` 改为其父目录，以便 UI 解释这次跳转。
        file_redirect: Option<String>,
    },
    ListFailed {
        session_id: String,
        path: String,
        error: String,
    },
    Disconnected {
        session_id: String,
        message: String,
    },
    TransferStarted {
        session_id: String,
        id: u64,
        name: String,
        direction: Direction,
        total: u64,
    },
    TransferTotal {
        id: u64,
        total: u64,
    },
    TransferProgress {
        id: u64,
        transferred: u64,
    },
    TransferDone {
        session_id: String,
        id: u64,
        name: String,
        direction: Direction,
        ok: bool,
        cancelled: bool,
        message: String,
    },
    /// 远程重命名 / 删除 / chmod 的结果。
    FileOpFinished {
        session_id: String,
        ok: bool,
        message: String,
    },
    /// 某个远程路径的详细 `stat` 信息。
    FileStat {
        path: String,
        result: Result<RemoteFileInfo, String>,
    },
    Error {
        message: String,
    },
}

/// SFTP 服务器告诉我们的关于单个路径的所有有用信息。
#[derive(Clone, Debug, Default)]
pub struct RemoteFileInfo {
    pub path: String,
    pub name: String,
    pub kind: String,
    pub size: u64,
    pub permissions: Option<u32>,
    pub uid: Option<u32>,
    pub user: Option<String>,
    pub gid: Option<u32>,
    pub group: Option<String>,
    pub accessed: Option<i64>,
    pub modified: Option<i64>,
}

#[derive(Debug)]
pub enum BackendCommand {
    Connect {
        profile: ConnectionProfile,
    },
    List {
        session_id: String,
        path: String,
    },
    /// 解析用户输入的路径：目录会直接列出，而文件路径会打开并列出其父目录。
    Locate {
        session_id: String,
        path: String,
    },
    Upload {
        session_id: String,
        local: PathBuf,
        remote: String,
        display_name: String,
    },
    Download {
        session_id: String,
        remote: String,
        local: PathBuf,
        display_name: String,
    },
    Disconnect {
        session_id: String,
    },
    RenameRemote {
        session_id: String,
        from: String,
        to: String,
    },
    DeleteRemote {
        session_id: String,
        path: String,
    },
    ChmodRemote {
        session_id: String,
        path: String,
        mode: u32,
    },
    StatRemote {
        session_id: String,
        path: String,
    },
}

/// 用户如何回答 [`BackendEvent::HostKeyVerification`] 提示。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostKeyDecision {
    /// 接受密钥，当 `remember` 为真时将其保存到已知主机列表。
    Trust { remember: bool },
    /// 因密钥不受信任而中止连接。
    Reject,
}

pub(crate) struct HostKeyReply {
    pub(crate) request_id: u64,
    pub(crate) decision: HostKeyDecision,
}

impl RemoteFileInfo {
    pub(crate) fn new(path: String, attributes: FileAttributes) -> Self {
        let file_type = attributes.file_type();
        let kind = if file_type.is_dir() {
            "目录"
        } else if file_type.is_symlink() {
            "符号链接"
        } else if file_type.is_file() {
            "文件"
        } else {
            "其他"
        };
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(path.as_str())
            .to_string();

        Self {
            path,
            name,
            kind: kind.to_string(),
            size: attributes.size.unwrap_or_default(),
            permissions: attributes.permissions,
            uid: attributes.uid,
            user: attributes.user,
            gid: attributes.gid,
            group: attributes.group,
            accessed: attributes.atime.map(|time| time as i64),
            modified: attributes.mtime.map(|time| time as i64),
        }
    }
}
