use super::messages::{BackendEvent, Direction};
use crate::model::{FileEntry, sort_entries};
use crate::util::{is_hidden, join_remote};
use async_channel::Sender;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::OpenFlags;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(crate) async fn list_dir(
    sftp: &SftpSession,
    path: &str,
) -> Result<(String, Vec<FileEntry>), String> {
    let canonical = sftp
        .canonicalize(path.to_string())
        .await
        .map_err(|error| format!("打开目录 {path} 失败：{error}"))?;

    let read_dir = sftp
        .read_dir(canonical.clone())
        .await
        .map_err(|error| format!("读取目录 {canonical} 失败：{error}"))?;

    let mut entries = Vec::new();
    for entry in read_dir {
        let name = entry.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let metadata = entry.metadata();
        let file_type = metadata.file_type();
        let is_dir = file_type.is_dir();
        entries.push(FileEntry {
            hidden: name.starts_with('.'),
            path: join_remote(&canonical, &name),
            name,
            is_dir,
            size: if is_dir { 0 } else { metadata.len() },
            modified: metadata.mtime.map(|time| time as i64),
            permissions: metadata.permissions,
        });
    }
    sort_entries(&mut entries);
    Ok((canonical, entries))
}

/// Resolves a pasted path. A directory is listed as usual; a file path falls
/// back to its parent directory, returning the file name so the UI can say
/// where it jumped to.
pub(crate) async fn locate_remote(
    sftp: &SftpSession,
    path: &str,
) -> Result<(String, Vec<FileEntry>, Option<String>), String> {
    match list_dir(sftp, path).await {
        Ok((directory, entries)) => Ok((directory, entries, None)),
        Err(list_error) => {
            // Listing failed, so the path is most likely a file. `metadata`
            // still works for file paths even when a server refuses to resolve
            // them with `canonicalize`.
            let metadata = sftp
                .metadata(path.to_string())
                .await
                .map_err(|_| list_error.clone())?;
            if metadata.file_type().is_dir() {
                return Err(list_error);
            }

            let trimmed = path.trim_end_matches('/');
            let parent = match trimmed.rfind('/') {
                Some(0) => "/".to_string(),
                Some(index) => trimmed[..index].to_string(),
                None => ".".to_string(),
            };
            let (directory, entries) = list_dir(sftp, &parent).await?;
            let name = trimmed
                .rsplit('/')
                .next()
                .filter(|name| !name.is_empty())
                .unwrap_or(path)
                .to_string();
            Ok((directory, entries, Some(name)))
        }
    }
}

/// Deletes a remote file, or a directory and everything below it.
pub(crate) async fn delete_remote_path(sftp: &SftpSession, root: &str) -> Result<(), String> {
    let metadata = sftp
        .symlink_metadata(root.to_string())
        .await
        .map_err(|error| format!("读取 {root} 失败：{error}"))?;

    if !metadata.file_type().is_dir() {
        return sftp
            .remove_file(root.to_string())
            .await
            .map_err(|error| format!("删除 {root} 失败：{error}"));
    }

    let mut stack = vec![root.to_string()];
    let mut dirs = Vec::new();

    while let Some(path) = stack.pop() {
        let read_dir = sftp
            .read_dir(path.clone())
            .await
            .map_err(|error| format!("读取目录 {path} 失败：{error}"))?;
        for entry in read_dir {
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let child = join_remote(&path, &name);
            if entry.file_type().is_dir() {
                stack.push(child);
            } else {
                sftp.remove_file(child.clone())
                    .await
                    .map_err(|error| format!("删除 {child} 失败：{error}"))?;
            }
        }
        dirs.push(path);
    }

    for dir in dirs.into_iter().rev() {
        sftp.remove_dir(dir.clone())
            .await
            .map_err(|error| format!("删除目录 {dir} 失败：{error}"))?;
    }

    Ok(())
}

pub(crate) fn local_total(root: &Path, cancel: &AtomicBool) -> Option<u64> {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(current) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let Ok(metadata) = std::fs::metadata(&current) else {
            continue;
        };
        if metadata.is_dir() {
            let Ok(read_dir) = std::fs::read_dir(&current) else {
                continue;
            };
            for entry in read_dir.flatten() {
                let Ok(metadata) = entry.metadata() else {
                    continue;
                };
                if is_hidden(&entry.file_name().to_string_lossy(), &metadata) {
                    continue;
                }
                stack.push(entry.path());
            }
        } else {
            total = total.saturating_add(metadata.len());
        }
    }
    Some(total)
}

pub(crate) async fn remote_total(
    sftp: &SftpSession,
    root: &str,
    cancel: &AtomicBool,
) -> Option<u64> {
    let mut total = 0u64;
    let mut stack = VecDeque::from([root.to_string()]);

    while let Some(path) = stack.pop_front() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let Ok(metadata) = sftp.metadata(path.clone()).await else {
            continue;
        };

        if metadata.file_type().is_dir() {
            let Ok(read_dir) = sftp.read_dir(path).await else {
                continue;
            };
            for entry in read_dir {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                if entry.file_type().is_dir() {
                    stack.push_back(entry.path());
                } else {
                    total = total.saturating_add(entry.metadata().len());
                }
            }
        } else {
            total = total.saturating_add(metadata.len());
        }
    }

    Some(total)
}

pub(crate) async fn upload_path(
    sftp: &SftpSession,
    local: &Path,
    remote: &str,
    events: &Sender<BackendEvent>,
    id: u64,
    transferred: &mut u64,
    last_emit: &mut u64,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消".to_string());
    }

    let metadata = tokio::fs::metadata(local)
        .await
        .map_err(|error| format!("读取本地文件 {} 失败：{error}", local.display()))?;

    if metadata.is_dir() {
        let _ = sftp.create_dir(remote.to_string()).await;
        let mut read_dir = tokio::fs::read_dir(local)
            .await
            .map_err(|error| format!("读取本地目录 {} 失败：{error}", local.display()))?;

        while let Some(entry) = read_dir
            .next_entry()
            .await
            .map_err(|error| format!("读取本地目录 {} 失败：{error}", local.display()))?
        {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消".to_string());
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(metadata) = entry.metadata().await else {
                continue;
            };
            if is_hidden(&name, &metadata) {
                continue;
            }
            let child_local = entry.path();
            let child_remote = join_remote(remote, &name);
            Box::pin(upload_path(
                sftp,
                &child_local,
                &child_remote,
                events,
                id,
                &mut *transferred,
                &mut *last_emit,
                cancel,
            ))
            .await?;
        }
    } else {
        let mut source = tokio::fs::File::open(local)
            .await
            .map_err(|error| format!("打开本地文件 {} 失败：{error}", local.display()))?;
        let mut target = sftp
            .open_with_flags(
                remote.to_string(),
                OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
            )
            .await
            .map_err(|error| format!("创建远程文件 {remote} 失败：{error}"))?;

        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消".to_string());
            }
            let read = source
                .read(&mut buffer)
                .await
                .map_err(|error| format!("读取本地文件 {} 失败：{error}", local.display()))?;
            if read == 0 {
                break;
            }
            target
                .write_all(&buffer[..read])
                .await
                .map_err(|error| format!("写入远程文件 {remote} 失败：{error}"))?;
            *transferred = transferred.saturating_add(read as u64);
            emit_progress_if_needed(events, id, transferred, last_emit).await;
        }

        target
            .shutdown()
            .await
            .map_err(|error| format!("关闭远程文件 {remote} 失败：{error}"))?;
    }

    Ok(())
}

pub(crate) async fn download_path(
    sftp: &SftpSession,
    remote: &str,
    local: &Path,
    events: &Sender<BackendEvent>,
    id: u64,
    transferred: &mut u64,
    last_emit: &mut u64,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消".to_string());
    }

    let metadata = sftp
        .metadata(remote.to_string())
        .await
        .map_err(|error| format!("读取远程路径 {remote} 失败：{error}"))?;

    if metadata.file_type().is_dir() {
        tokio::fs::create_dir_all(local)
            .await
            .map_err(|error| format!("创建本地目录 {} 失败：{error}", local.display()))?;

        let read_dir = sftp
            .read_dir(remote.to_string())
            .await
            .map_err(|error| format!("读取远程目录 {remote} 失败：{error}"))?;

        for entry in read_dir {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消".to_string());
            }
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let child_remote = join_remote(remote, &name);
            let child_local = local.join(&name);
            Box::pin(download_path(
                sftp,
                &child_remote,
                &child_local,
                events,
                id,
                &mut *transferred,
                &mut *last_emit,
                cancel,
            ))
            .await?;
        }
    } else {
        if let Some(parent) = local.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|error| format!("创建本地目录 {} 失败：{error}", parent.display()))?;
        }

        let mut source = sftp
            .open_with_flags(remote.to_string(), OpenFlags::READ)
            .await
            .map_err(|error| format!("打开远程文件 {remote} 失败：{error}"))?;
        let mut target = tokio::fs::File::create(local)
            .await
            .map_err(|error| format!("创建本地文件 {} 失败：{error}", local.display()))?;

        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消".to_string());
            }
            let read = source
                .read(&mut buffer)
                .await
                .map_err(|error| format!("读取远程文件 {remote} 失败：{error}"))?;
            if read == 0 {
                break;
            }
            target
                .write_all(&buffer[..read])
                .await
                .map_err(|error| format!("写入本地文件 {} 失败：{error}", local.display()))?;
            *transferred = transferred.saturating_add(read as u64);
            emit_progress_if_needed(events, id, transferred, last_emit).await;
        }

        target
            .flush()
            .await
            .map_err(|error| format!("写入本地文件 {} 失败：{error}", local.display()))?;
    }

    Ok(())
}

pub(crate) async fn emit_progress_if_needed(
    events: &Sender<BackendEvent>,
    id: u64,
    transferred: &mut u64,
    last_emit: &mut u64,
) {
    if transferred.saturating_sub(*last_emit) >= 512 * 1024 {
        *last_emit = *transferred;
        let _ = events
            .send(BackendEvent::TransferProgress {
                id,
                transferred: *transferred,
            })
            .await;
    }
}

pub(crate) async fn emit_transfer_done(
    events: &Sender<BackendEvent>,
    session_id: String,
    id: u64,
    name: String,
    direction: Direction,
    result: Result<(), String>,
    cancelled: bool,
) {
    let (ok, cancelled, message) = if cancelled {
        (false, true, "已取消".to_string())
    } else {
        match result {
            Ok(()) => (true, false, format!("{}完成", direction.label())),
            Err(error) => (false, false, error),
        }
    };
    let _ = events
        .send(BackendEvent::TransferDone {
            session_id,
            id,
            name,
            direction,
            ok,
            cancelled,
            message,
        })
        .await;
}
