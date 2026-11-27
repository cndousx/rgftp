use super::client::{Client, ClientHandler, connect_client};
use super::fs::{
    delete_remote_path, download_path, emit_transfer_done, list_dir, local_total, locate_remote,
    remote_total, upload_path,
};
use super::messages::{
    BackendCommand, BackendEvent, Direction, HostKeyDecision, HostKeyReply, RemoteFileInfo,
};
use async_channel::Sender;
use russh_sftp::protocol::FileAttributes;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct SftpWorker {
    tx: tokio::sync::mpsc::UnboundedSender<BackendCommand>,
    host_key_tx: tokio::sync::mpsc::UnboundedSender<HostKeyReply>,
    cancel: Arc<AtomicBool>,
}

impl SftpWorker {
    pub fn spawn(events: Sender<BackendEvent>) -> Self {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<BackendCommand>();
        let (host_key_tx, host_key_rx) = tokio::sync::mpsc::unbounded_channel::<HostKeyReply>();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();

        std::thread::Builder::new()
            .name("rgftp-sftp".to_string())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build();

                let Ok(runtime) = runtime else {
                    let _ = events.send_blocking(BackendEvent::Error {
                        message: "无法启动网络运行时".to_string(),
                    });
                    return;
                };

                runtime.block_on(async move {
                    let mut clients: HashMap<String, Arc<Client>> = HashMap::new();
                    let mut next_transfer_id = 1u64;
                    let mut next_host_key_request = 1u64;
                    // Pending host-key prompts, keyed by request id. UI answers
                    // arrive on their own channel because the command loop is
                    // blocked inside `connect_client` while a key is checked.
                    let pending_host_keys: Arc<
                        tokio::sync::Mutex<
                            HashMap<u64, tokio::sync::oneshot::Sender<HostKeyDecision>>,
                        >,
                    > = Arc::new(tokio::sync::Mutex::new(HashMap::new()));
                    {
                        let pending_host_keys = pending_host_keys.clone();
                        let mut host_key_rx = host_key_rx;
                        tokio::spawn(async move {
                            while let Some(reply) = host_key_rx.recv().await {
                                let sender =
                                    pending_host_keys.lock().await.remove(&reply.request_id);
                                if let Some(sender) = sender {
                                    let _ = sender.send(reply.decision);
                                }
                            }
                        });
                    }

                    // Poll the SSH handles so a server-side disconnect is
                    // noticed even while the command queue is idle. Ticks are
                    // skipped while a command (e.g. a large transfer) is
                    // running; the failed command reports the error instead.
                    let mut health_check = tokio::time::interval(std::time::Duration::from_secs(2));
                    health_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

                    loop {
                        let command = tokio::select! {
                            command = rx.recv() => {
                                let Some(command) = command else {
                                    break;
                                };
                                command
                            }
                            _ = health_check.tick() => {
                                let disconnected: Vec<String> = clients
                                    .iter()
                                    .filter(|(_, client)| client.session.is_closed())
                                    .map(|(session_id, _)| session_id.clone())
                                    .collect();
                                for session_id in disconnected {
                                    clients.remove(&session_id);
                                    let _ = events
                                        .send(BackendEvent::Disconnected {
                                            session_id,
                                            message: "服务端已断开连接".to_string(),
                                        })
                                        .await;
                                }
                                continue;
                            }
                        };

                        match command {
                            BackendCommand::Connect { profile } => {
                                clients.remove(&profile.id);

                                let request_id = next_host_key_request;
                                next_host_key_request += 1;
                                let (decision_tx, decision_rx) = tokio::sync::oneshot::channel();
                                pending_host_keys
                                    .lock()
                                    .await
                                    .insert(request_id, decision_tx);
                                let handler = ClientHandler {
                                    profile_id: profile.id.clone(),
                                    host: profile.host.clone(),
                                    port: profile.port,
                                    events: events.clone(),
                                    request_id,
                                    decision: Some(decision_rx),
                                };

                                let result = connect_client(&profile, handler).await;
                                // Neither branch needs the slot anymore: either
                                // the key was answered, or the connection failed
                                // before asking.
                                pending_host_keys.lock().await.remove(&request_id);

                                match result {
                                    Ok(new_client) => {
                                        let requested = if profile.remote_dir.trim().is_empty() {
                                            ".".to_string()
                                        } else {
                                            profile.remote_dir.trim().to_string()
                                        };
                                        let home = match new_client
                                            .sftp
                                            .canonicalize(requested.clone())
                                            .await
                                        {
                                            Ok(path) => path,
                                            Err(_) => new_client
                                                .sftp
                                                .canonicalize(".")
                                                .await
                                                .unwrap_or_else(|_| "/".to_string()),
                                        };

                                        let _ = events
                                            .send(BackendEvent::Connected {
                                                profile_id: profile.id.clone(),
                                                home: home.clone(),
                                            })
                                            .await;

                                        match list_dir(&new_client.sftp, &home).await {
                                            Ok((path, entries)) => {
                                                let _ = events
                                                    .send(BackendEvent::Listed {
                                                        session_id: profile.id.clone(),
                                                        path,
                                                        entries,
                                                        file_redirect: None,
                                                    })
                                                    .await;
                                            }
                                            Err(error) => {
                                                let _ = events
                                                    .send(BackendEvent::ListFailed {
                                                        session_id: profile.id.clone(),
                                                        path: home,
                                                        error,
                                                    })
                                                    .await;
                                            }
                                        }

                                        clients.insert(profile.id.clone(), Arc::new(new_client));
                                    }
                                    Err(error) => {
                                        let _ = events
                                            .send(BackendEvent::ConnectFailed {
                                                profile_id: profile.id,
                                                error,
                                            })
                                            .await;
                                    }
                                }
                            }
                            BackendCommand::List { session_id, path } => {
                                let Some(active) = clients.get(&session_id) else {
                                    let _ = events
                                        .send(BackendEvent::ListFailed {
                                            session_id,
                                            path,
                                            error: "尚未连接服务器".to_string(),
                                        })
                                        .await;
                                    continue;
                                };

                                match list_dir(&active.sftp, &path).await {
                                    Ok((path, entries)) => {
                                        let _ = events
                                            .send(BackendEvent::Listed {
                                                session_id,
                                                path,
                                                entries,
                                                file_redirect: None,
                                            })
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = events
                                            .send(BackendEvent::ListFailed {
                                                session_id,
                                                path,
                                                error,
                                            })
                                            .await;
                                    }
                                }
                            }
                            BackendCommand::Locate { session_id, path } => {
                                let Some(active) = clients.get(&session_id) else {
                                    let _ = events
                                        .send(BackendEvent::ListFailed {
                                            session_id,
                                            path,
                                            error: "尚未连接服务器".to_string(),
                                        })
                                        .await;
                                    continue;
                                };

                                match locate_remote(&active.sftp, &path).await {
                                    Ok((path, entries, file_redirect)) => {
                                        let _ = events
                                            .send(BackendEvent::Listed {
                                                session_id,
                                                path,
                                                entries,
                                                file_redirect,
                                            })
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = events
                                            .send(BackendEvent::ListFailed {
                                                session_id,
                                                path,
                                                error,
                                            })
                                            .await;
                                    }
                                }
                            }
                            BackendCommand::Upload {
                                session_id,
                                local,
                                remote,
                                display_name,
                            } => {
                                let id = next_transfer_id;
                                next_transfer_id += 1;

                                let Some(active) = clients.get(&session_id) else {
                                    let _ = events
                                        .send(BackendEvent::TransferStarted {
                                            session_id: session_id.clone(),
                                            id,
                                            name: display_name.clone(),
                                            direction: Direction::Upload,
                                            total: 0,
                                        })
                                        .await;
                                    emit_transfer_done(
                                        &events,
                                        session_id,
                                        id,
                                        display_name,
                                        Direction::Upload,
                                        Err("尚未连接服务器".to_string()),
                                        false,
                                    )
                                    .await;
                                    continue;
                                };
                                let active = Arc::clone(active);

                                worker_cancel.store(false, Ordering::SeqCst);

                                // Transfers run on their own task so the command
                                // loop keeps serving other sessions. Without this
                                // a large upload to one server would block lists and
                                // disconnects for every other server.
                                let events = events.clone();
                                let worker_cancel = Arc::clone(&worker_cancel);
                                tokio::spawn(async move {
                                    let _ = events
                                        .send(BackendEvent::TransferStarted {
                                            session_id: session_id.clone(),
                                            id,
                                            name: display_name.clone(),
                                            direction: Direction::Upload,
                                            total: 0,
                                        })
                                        .await;

                                    let Some(total) = local_total(&local, &worker_cancel) else {
                                        emit_transfer_done(
                                            &events,
                                            session_id,
                                            id,
                                            display_name,
                                            Direction::Upload,
                                            Err("已取消".to_string()),
                                            true,
                                        )
                                        .await;
                                        worker_cancel.store(false, Ordering::SeqCst);
                                        return;
                                    };

                                    let _ = events
                                        .send(BackendEvent::TransferTotal { id, total })
                                        .await;

                                    let mut transferred = 0u64;
                                    let mut last_emit = 0u64;
                                    let result = upload_path(
                                        &active.sftp,
                                        &local,
                                        &remote,
                                        &events,
                                        id,
                                        &mut transferred,
                                        &mut last_emit,
                                        &worker_cancel,
                                    )
                                    .await;

                                    let _ = events
                                        .send(BackendEvent::TransferProgress { id, transferred })
                                        .await;

                                    let cancelled =
                                        result.is_err() && worker_cancel.load(Ordering::SeqCst);
                                    emit_transfer_done(
                                        &events,
                                        session_id,
                                        id,
                                        display_name,
                                        Direction::Upload,
                                        result,
                                        cancelled,
                                    )
                                    .await;
                                    worker_cancel.store(false, Ordering::SeqCst);
                                });
                            }
                            BackendCommand::Download {
                                session_id,
                                remote,
                                local,
                                display_name,
                            } => {
                                let id = next_transfer_id;
                                next_transfer_id += 1;

                                let Some(active) = clients.get(&session_id) else {
                                    let _ = events
                                        .send(BackendEvent::TransferStarted {
                                            session_id: session_id.clone(),
                                            id,
                                            name: display_name.clone(),
                                            direction: Direction::Download,
                                            total: 0,
                                        })
                                        .await;
                                    emit_transfer_done(
                                        &events,
                                        session_id,
                                        id,
                                        display_name,
                                        Direction::Download,
                                        Err("尚未连接服务器".to_string()),
                                        false,
                                    )
                                    .await;
                                    continue;
                                };
                                let active = Arc::clone(active);

                                worker_cancel.store(false, Ordering::SeqCst);

                                let events = events.clone();
                                let worker_cancel = Arc::clone(&worker_cancel);
                                tokio::spawn(async move {
                                    let _ = events
                                        .send(BackendEvent::TransferStarted {
                                            session_id: session_id.clone(),
                                            id,
                                            name: display_name.clone(),
                                            direction: Direction::Download,
                                            total: 0,
                                        })
                                        .await;

                                    let Some(total) =
                                        remote_total(&active.sftp, &remote, &worker_cancel).await
                                    else {
                                        emit_transfer_done(
                                            &events,
                                            session_id,
                                            id,
                                            display_name,
                                            Direction::Download,
                                            Err("已取消".to_string()),
                                            true,
                                        )
                                        .await;
                                        worker_cancel.store(false, Ordering::SeqCst);
                                        return;
                                    };

                                    let _ = events
                                        .send(BackendEvent::TransferTotal { id, total })
                                        .await;

                                    let mut transferred = 0u64;
                                    let mut last_emit = 0u64;
                                    let result = download_path(
                                        &active.sftp,
                                        &remote,
                                        &local,
                                        &events,
                                        id,
                                        &mut transferred,
                                        &mut last_emit,
                                        &worker_cancel,
                                    )
                                    .await;

                                    let _ = events
                                        .send(BackendEvent::TransferProgress { id, transferred })
                                        .await;

                                    let cancelled =
                                        result.is_err() && worker_cancel.load(Ordering::SeqCst);
                                    emit_transfer_done(
                                        &events,
                                        session_id,
                                        id,
                                        display_name,
                                        Direction::Download,
                                        result,
                                        cancelled,
                                    )
                                    .await;
                                    worker_cancel.store(false, Ordering::SeqCst);
                                });
                            }
                            BackendCommand::Disconnect { session_id } => {
                                let had_client = clients.remove(&session_id).is_some();
                                let _ = events
                                    .send(BackendEvent::Disconnected {
                                        session_id,
                                        message: if had_client {
                                            "已断开连接".to_string()
                                        } else {
                                            "当前没有活动连接".to_string()
                                        },
                                    })
                                    .await;
                            }
                            BackendCommand::RenameRemote {
                                session_id,
                                from,
                                to,
                            } => {
                                let message = match clients.get(&session_id) {
                                    Some(active) => match active.sftp.rename(from, to).await {
                                        Ok(()) => ("已重命名".to_string(), true),
                                        Err(error) => (format!("重命名失败：{error}"), false),
                                    },
                                    None => ("尚未连接服务器".to_string(), false),
                                };
                                let _ = events
                                    .send(BackendEvent::FileOpFinished {
                                        session_id,
                                        ok: message.1,
                                        message: message.0,
                                    })
                                    .await;
                            }
                            BackendCommand::DeleteRemote { session_id, path } => {
                                let message = match clients.get(&session_id) {
                                    Some(active) => {
                                        match delete_remote_path(&active.sftp, &path).await {
                                            Ok(()) => ("已删除".to_string(), true),
                                            Err(error) => (format!("删除失败：{error}"), false),
                                        }
                                    }
                                    None => ("尚未连接服务器".to_string(), false),
                                };
                                let _ = events
                                    .send(BackendEvent::FileOpFinished {
                                        session_id,
                                        ok: message.1,
                                        message: message.0,
                                    })
                                    .await;
                            }
                            BackendCommand::ChmodRemote {
                                session_id,
                                path,
                                mode,
                            } => {
                                let message = match clients.get(&session_id) {
                                    Some(active) => {
                                        let attributes = FileAttributes {
                                            permissions: Some(mode),
                                            ..Default::default()
                                        };
                                        match active.sftp.set_metadata(path, attributes).await {
                                            Ok(()) => ("权限已修改".to_string(), true),
                                            Err(error) => (format!("修改权限失败：{error}"), false),
                                        }
                                    }
                                    None => ("尚未连接服务器".to_string(), false),
                                };
                                let _ = events
                                    .send(BackendEvent::FileOpFinished {
                                        session_id,
                                        ok: message.1,
                                        message: message.0,
                                    })
                                    .await;
                            }
                            BackendCommand::StatRemote { session_id, path } => {
                                let result = match clients.get(&session_id) {
                                    Some(active) => {
                                        match active.sftp.metadata(path.clone()).await {
                                            Ok(attributes) => {
                                                Ok(RemoteFileInfo::new(path.clone(), attributes))
                                            }
                                            Err(error) => Err(format!("读取文件信息失败：{error}")),
                                        }
                                    }
                                    None => Err("尚未连接服务器".to_string()),
                                };
                                let _ = events.send(BackendEvent::FileStat { path, result }).await;
                            }
                        }
                    }
                });
            })
            .expect("failed to spawn SFTP worker thread");

        Self {
            tx,
            host_key_tx,
            cancel,
        }
    }

    pub fn send(&self, command: BackendCommand) {
        let _ = self.tx.send(command);
    }

    /// Answers a pending [`BackendEvent::HostKeyVerification`] prompt.
    ///
    /// This uses its own channel because the worker is blocked waiting for the
    /// decision while the command queue is paused.
    pub fn respond_host_key(&self, request_id: u64, decision: HostKeyDecision) {
        let _ = self.host_key_tx.send(HostKeyReply {
            request_id,
            decision,
        });
    }

    /// Ask the active upload/download to stop at the next chunk boundary.
    ///
    /// This is deliberately separate from [`Self::send`]: the worker is busy
    /// while transferring, so cancellation must not wait in the command queue.
    pub fn cancel_current_transfer(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}
