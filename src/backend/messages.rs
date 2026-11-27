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
    /// The server presented a host key that is unknown or has changed.
    ///
    /// The worker waits for [`HostKeyDecision`] before the SSH handshake can
    /// continue, so the UI must always answer this request.
    HostKeyVerification {
        profile_id: String,
        request_id: u64,
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
        /// Fingerprint of the key that was trusted before, when it changed.
        previous_fingerprint: Option<String>,
    },
    Listed {
        session_id: String,
        path: String,
        entries: Vec<FileEntry>,
        /// Set when the requested path was a file and `path` is its parent
        /// directory instead, so the UI can explain the redirect.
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
    /// Result of a remote rename / delete / chmod.
    FileOpFinished {
        session_id: String,
        ok: bool,
        message: String,
    },
    /// Detailed `stat` information for one remote path.
    FileStat {
        path: String,
        result: Result<RemoteFileInfo, String>,
    },
    Error {
        message: String,
    },
}

/// Everything useful the SFTP server tells us about a single path.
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
    /// Resolves a user-typed path: directories are listed directly, while a
    /// file path opens and lists its parent directory.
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

/// How the user answered a [`BackendEvent::HostKeyVerification`] prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostKeyDecision {
    /// Accept the key, saving it to the known-hosts list when `remember`.
    Trust { remember: bool },
    /// Abort the connection because the key was not trusted.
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
