use super::widgets::filter_entries;
use super::*;

impl RgFtpApp {
    pub(super) fn load_local_dir(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let read_dir = std::fs::read_dir(&path);
        match read_dir {
            Ok(read_dir) => {
                let mut entries = Vec::new();
                for entry in read_dir.flatten() {
                    let entry_path = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    let Ok(metadata) = entry.metadata() else {
                        continue;
                    };
                    let is_dir = metadata.is_dir();
                    let hidden = crate::util::is_hidden(&name, &metadata);
                    let modified = metadata
                        .modified()
                        .ok()
                        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                        .map(|duration| duration.as_secs() as i64);
                    entries.push(FileEntry {
                        path: entry_path.to_string_lossy().to_string(),
                        name,
                        is_dir,
                        hidden,
                        size: if is_dir { 0 } else { metadata.len() },
                        modified,
                        permissions: None,
                    });
                }
                sort_entries(&mut entries);
                let all_entries = Arc::new(entries);
                self.local.entries =
                    Arc::new(filter_entries(&all_entries, &self.local_query, false));
                self.local.all_entries = all_entries;
                self.local.path = path.clone();
                self.local.selection.clear();
                self.local.error = None;
                self.local_scroll.scroll_to_item(0, ScrollStrategy::Top);
                self.settings.local_dir = Some(path);
                self.settings.save();
            }
            Err(error) => {
                self.local.error = Some(format!("无法打开目录 {}：{error}", path.display()));
                self.local.path = path;
                self.local.entries = Arc::new(Vec::new());
                self.local.all_entries = Arc::new(Vec::new());
                self.local.selection.clear();
            }
        }
        Self::refresh_scrollbar_layout(cx);
        cx.notify();
    }

    pub(super) fn refresh_local(&mut self, cx: &mut Context<Self>) {
        let path = self.local.path.clone();
        self.load_local_dir(path, cx);
    }

    pub(super) fn local_up(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.local.path.parent() {
            let parent = parent.to_path_buf();
            self.load_local_dir(parent, cx);
        }
    }

    pub(super) fn local_home(&mut self, cx: &mut Context<Self>) {
        if let Some(home) = dirs::home_dir() {
            self.load_local_dir(home, cx);
        }
    }

    pub(super) fn refresh_session_remote(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return;
        };
        session.pane.loading = true;
        session.pane.error = None;
        let path = session.pane.path.clone();
        self.worker.send(BackendCommand::List {
            session_id: session_id.to_string(),
            path,
        });
        cx.notify();
    }

    pub(super) fn refresh_remote(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.active_session.clone() else {
            self.status = "尚未连接服务器".into();
            self.status_kind = StatusKind::Info;
            cx.notify();
            return;
        };
        self.refresh_session_remote(&session_id, cx);
    }

    pub(super) fn remote_up(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.active_session_state() else {
            return;
        };
        let parent = remote_parent(&session.pane.path);
        self.open_remote_dir(parent, cx);
    }

    pub(super) fn remote_home(&mut self, cx: &mut Context<Self>) {
        if let Some(home) = self
            .active_session_state()
            .map(|session| session.home.clone())
        {
            self.open_remote_dir(home, cx);
        }
    }

    /// Resolves a path pasted into the remote path box. Directories open
    /// directly; file paths open their parent directory and explain the jump.
    pub(super) fn navigate_remote_path(&mut self, raw: String, cx: &mut Context<Self>) {
        let path = raw.trim().to_string();
        if path.is_empty() {
            return;
        }
        let Some(session_id) = self.active_session.clone() else {
            self.push_toast(ToastKind::Error, "请先连接服务器", cx);
            return;
        };
        let Some(session) = self.sessions.get_mut(&session_id) else {
            return;
        };
        session.pane.path = path.clone();
        session.pane.loading = true;
        session.pane.error = None;
        session.pane.selection.clear();
        self.pending_path_jump = true;
        self.worker
            .send(BackendCommand::Locate { session_id, path });
        cx.notify();
    }

    /// Mirrors the active session's path into the editable path box. While the
    /// box has focus it is left alone unless `force` is set, so background
    /// refreshes cannot overwrite a path the user is typing.
    pub(super) fn sync_remote_path_input(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self
            .active_session_state()
            .map(|session| session.pane.path.clone())
            .unwrap_or_default();
        let state = self.remote_path.clone();
        state.update(cx, |state, cx| {
            if state.value().as_ref() == path {
                return;
            }
            if force || !state.focus_handle(cx).is_focused(window) {
                state.set_value(path, window, cx);
            }
        });
    }

    pub(super) fn open_remote_dir(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(session_id) = self.active_session.clone() else {
            return;
        };
        let Some(session) = self.sessions.get_mut(&session_id) else {
            return;
        };
        session.pane.path = path.clone();
        session.pane.loading = true;
        session.pane.error = None;
        session.pane.selection.clear();
        // Mouse navigation should refresh the path box immediately, even if
        // the box still holds focus from an earlier edit.
        self.pending_path_jump = true;
        self.worker.send(BackendCommand::List { session_id, path });
        cx.notify();
    }

    pub(super) fn toggle_hidden_files(&mut self, cx: &mut Context<Self>) {
        self.show_hidden_files = !self.show_hidden_files;
        let show_hidden = self.show_hidden_files;
        let query = self.remote_query.clone();
        for session in self.sessions.values_mut() {
            session.pane.entries = Arc::new(filter_entries(
                &session.pane.all_entries,
                &query,
                show_hidden,
            ));
            session.pane.selection.clear();
            session.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        cx.notify();
    }

    /// Applies the local search box to the current directory listing.
    pub(super) fn set_local_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.local_query = query;
        self.local.entries = Arc::new(filter_entries(
            &self.local.all_entries,
            &self.local_query,
            false,
        ));
        self.local.selection.clear();
        self.local_scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// Applies the remote search box to every open session.
    pub(super) fn set_remote_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.remote_query = query;
        let query = self.remote_query.clone();
        let show_hidden = self.show_hidden_files;
        for session in self.sessions.values_mut() {
            session.pane.entries = Arc::new(filter_entries(
                &session.pane.all_entries,
                &query,
                show_hidden,
            ));
            session.pane.selection.clear();
            session.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        cx.notify();
    }

    /// Handles a row click. `shift` extends the selection from the anchor and
    /// `toggle` (Ctrl / Cmd) adds or removes a single row.
    pub(super) fn on_entry_click(
        &mut self,
        side: Side,
        index: usize,
        click_count: usize,
        shift: bool,
        toggle: bool,
        cx: &mut Context<Self>,
    ) {
        match side {
            Side::Local => {
                self.local
                    .selection
                    .apply_click(index, shift, toggle, self.local.entries.len());
                if click_count >= 2
                    && !shift
                    && !toggle
                    && let Some(entry) = self.local.entries.get(index).cloned()
                    && entry.is_dir
                {
                    self.load_local_dir(PathBuf::from(entry.path), cx);
                    return;
                }
            }
            Side::Remote => {
                let Some(session) = self.active_session_state_mut() else {
                    return;
                };
                let len = session.pane.entries.len();
                session
                    .pane
                    .selection
                    .apply_click(index, shift, toggle, len);
                let entry = session.pane.entries.get(index).cloned();
                if click_count >= 2
                    && !shift
                    && !toggle
                    && let Some(entry) = entry
                    && entry.is_dir
                {
                    self.open_remote_dir(entry.path, cx);
                    return;
                }
            }
        }
        cx.notify();
    }
}
