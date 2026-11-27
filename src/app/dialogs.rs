use super::widgets::make_input;
use super::*;

impl RgFtpApp {
    pub(super) fn close_dialog(&mut self, cx: &mut Context<Self>) {
        // Dismissing the host-key prompt rejects the key, so the pending SSH
        // handshake is always answered instead of hanging forever.
        if let DialogState::HostKey(prompt) = &self.dialog {
            let request_id = prompt.request_id;
            self.worker
                .respond_host_key(request_id, HostKeyDecision::Reject);
            self.dialog = DialogState::None;
            self.status = "已取消连接：未信任服务器主机密钥".into();
            self.status_kind = StatusKind::Info;
            cx.notify();
            return;
        }

        // Dismissing an overwrite prompt skips that file and moves on to the
        // next conflicting transfer, if any.
        if let DialogState::Confirm(confirm) = &self.dialog {
            match &confirm.action {
                ConfirmAction::UploadOverwrite(_) => {
                    self.pending_upload_overwrite.pop_front();
                    self.dialog = DialogState::None;
                    self.prompt_next_conflict(cx);
                    cx.notify();
                    return;
                }
                ConfirmAction::DownloadOverwrite(download) => {
                    let name = download.name.clone();
                    self.pending_download_overwrite.pop_front();
                    self.dialog = DialogState::None;
                    // Cancelling the prompt stops this download instead of
                    // overwriting the existing local file.
                    self.status = format!("已取消下载：{name}").into();
                    self.status_kind = StatusKind::Info;
                    self.push_toast(ToastKind::Cancel, format!("下载已取消：{name}"), cx);
                    self.prompt_next_conflict(cx);
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }

        self.dialog = DialogState::None;
        cx.notify();
    }

    pub(super) fn open_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        let name = make_input(window, cx, "例如：生产环境", "", false);
        self.dialog = DialogState::Group(GroupForm {
            editing_id: None,
            name,
            error: None,
        });
        if let DialogState::Group(form) = &self.dialog {
            form.name.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    pub(super) fn open_edit_group(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let Some(group) = self.settings.group(id).cloned() else {
            return;
        };
        let name = make_input(window, cx, "分组名称", &group.name, false);
        self.dialog = DialogState::Group(GroupForm {
            editing_id: Some(group.id),
            name,
            error: None,
        });
        if let DialogState::Group(form) = &self.dialog {
            form.name.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    pub(super) fn open_new_connection(
        &mut self,
        group_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let group_id = group_id
            .filter(|id| self.settings.groups.iter().any(|group| &group.id == id))
            .or_else(|| self.settings.groups.first().map(|group| group.id.clone()));
        let Some(group_id) = group_id else {
            let message: SharedString = "请先创建一个分组，再新建连接".into();
            self.status = message.clone();
            self.status_kind = StatusKind::Error;
            self.push_toast(ToastKind::Error, message, cx);
            self.open_new_group(window, cx);
            return;
        };
        let name = make_input(window, cx, "连接名称", "", false);
        let host = make_input(window, cx, "example.com", "", false);
        let port = make_input(window, cx, "22", "22", false);
        let username = make_input(window, cx, "root", "", false);
        let password = make_input(window, cx, "密码", "", true);
        let key_path = make_input(window, cx, "~/.ssh/id_ed25519", "~/.ssh/id_ed25519", false);
        let passphrase = make_input(window, cx, "私钥口令（可选）", "", true);
        let remote_dir = make_input(window, cx, "/home/user（可选）", "", false);

        self.dialog = DialogState::Connection(ConnectionForm {
            editing_id: None,
            copying: false,
            group_id: Some(group_id),
            name,
            host,
            port,
            username,
            password,
            key_path,
            passphrase,
            remote_dir,
            use_key: false,
            error: None,
        });
        if let DialogState::Connection(form) = &self.dialog {
            form.name.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    pub(super) fn open_edit_connection(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let Some(profile) = self.settings.connection(id).cloned() else {
            return;
        };
        let (use_key, password_value, key_path, passphrase) = match &profile.auth {
            AuthMethod::Password { password } => {
                (false, password.clone(), String::new(), String::new())
            }
            AuthMethod::PrivateKey { path, passphrase } => {
                (true, String::new(), path.clone(), passphrase.clone())
            }
        };

        let name = make_input(window, cx, "连接名称", &profile.name, false);
        let host = make_input(window, cx, "example.com", &profile.host, false);
        let port = make_input(window, cx, "22", &profile.port.to_string(), false);
        let username = make_input(window, cx, "root", &profile.username, false);
        let password = make_input(window, cx, "密码", &password_value, true);
        let key_path = make_input(window, cx, "~/.ssh/id_ed25519", &key_path, false);
        let passphrase = make_input(window, cx, "私钥口令（可选）", &passphrase, true);
        let remote_dir = make_input(window, cx, "/home/user（可选）", &profile.remote_dir, false);

        self.dialog = DialogState::Connection(ConnectionForm {
            editing_id: Some(profile.id),
            copying: false,
            group_id: profile.group_id,
            name,
            host,
            port,
            username,
            password,
            key_path,
            passphrase,
            remote_dir,
            use_key,
            error: None,
        });
        if let DialogState::Connection(form) = &self.dialog {
            form.name.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    pub(super) fn open_copy_connection(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let Some(profile) = self.settings.connection(id).cloned() else {
            return;
        };
        let (use_key, password_value, key_path, passphrase) = match &profile.auth {
            AuthMethod::Password { password } => {
                (false, password.clone(), String::new(), String::new())
            }
            AuthMethod::PrivateKey { path, passphrase } => {
                (true, String::new(), path.clone(), passphrase.clone())
            }
        };

        let name = make_input(
            window,
            cx,
            "连接名称",
            &format!("{} 副本", profile.name),
            false,
        );
        let host = make_input(window, cx, "example.com", &profile.host, false);
        let port = make_input(window, cx, "22", &profile.port.to_string(), false);
        let username = make_input(window, cx, "root", &profile.username, false);
        let password = make_input(window, cx, "密码", &password_value, true);
        let key_path = make_input(window, cx, "~/.ssh/id_ed25519", &key_path, false);
        let passphrase = make_input(window, cx, "私钥口令（可选）", &passphrase, true);
        let remote_dir = make_input(window, cx, "/home/user（可选）", &profile.remote_dir, false);

        self.dialog = DialogState::Connection(ConnectionForm {
            editing_id: None,
            copying: true,
            group_id: profile.group_id,
            name,
            host,
            port,
            username,
            password,
            key_path,
            passphrase,
            remote_dir,
            use_key,
            error: None,
        });
        if let DialogState::Connection(form) = &self.dialog {
            form.name.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    pub(super) fn open_confirm(
        &mut self,
        title: &str,
        message: String,
        action: ConfirmAction,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.dialog = DialogState::Confirm(ConfirmDialog {
            title: title.to_string().into(),
            message: message.into(),
            action,
            confirm_label: "删除".into(),
            confirm_icon: IconName::Trash,
            danger: true,
        });
        cx.notify();
    }

    /// Asks before overwriting a remote file that was just dropped onto the
    /// server pane.
    pub(super) fn prompt_next_upload_overwrite(&mut self, cx: &mut Context<Self>) {
        let Some(upload) = self.pending_upload_overwrite.front().cloned() else {
            return;
        };
        self.dialog = DialogState::Confirm(ConfirmDialog {
            title: "文件已存在".into(),
            message: format!("服务器当前目录已存在“{}”，是否覆盖？", upload.name).into(),
            action: ConfirmAction::UploadOverwrite(upload),
            confirm_label: "覆盖".into(),
            confirm_icon: IconName::Upload,
            danger: false,
        });
        // The dialog can appear while the app is not focused, so play a sound
        // and blink a red badge on the taskbar button as well.
        crate::taskbar::notify();
        cx.notify();
    }

    /// Asks before overwriting a local file when downloading. The download is
    /// only queued after the user confirms.
    pub(super) fn prompt_next_download_overwrite(&mut self, cx: &mut Context<Self>) {
        let Some(download) = self.pending_download_overwrite.front().cloned() else {
            return;
        };
        self.dialog = DialogState::Confirm(ConfirmDialog {
            title: "文件已存在".into(),
            message: format!("本地目录已存在“{}”，是否覆盖？", download.name).into(),
            action: ConfirmAction::DownloadOverwrite(download),
            confirm_label: "覆盖".into(),
            confirm_icon: IconName::Download,
            danger: false,
        });
        crate::taskbar::notify();
        cx.notify();
    }

    /// Shows the next pending overwrite confirmation, or drops the taskbar
    /// attention badge once both upload and download prompts are handled.
    pub(super) fn prompt_next_conflict(&mut self, cx: &mut Context<Self>) {
        if !self.pending_download_overwrite.is_empty() {
            self.prompt_next_download_overwrite(cx);
        } else if !self.pending_upload_overwrite.is_empty() {
            self.prompt_next_upload_overwrite(cx);
        } else {
            crate::taskbar::clear_notification();
        }
    }

    pub(super) fn open_context_menu(
        &mut self,
        target: ContextTarget,
        position: gpui_kit::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = Some(ContextMenuState { position, target });
        cx.notify();
    }

    pub(super) fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        self.context_menu = None;
        cx.notify();
    }

    /// Explains why a right click did not open the file context menu while
    /// several files are selected.
    pub(super) fn report_context_menu_disabled(&mut self, count: usize, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.status = format!("已选中 {count} 个项目：批量选择时右键菜单不可用").into();
        self.status_kind = StatusKind::Info;
        cx.notify();
    }

    pub(super) fn open_file_context_menu(
        &mut self,
        side: Side,
        path: String,
        position: gpui_kit::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        // With more than one file selected the context menu is disabled: menu
        // actions only apply to a single file, so the selection is kept as-is.
        let multi_count = match side {
            Side::Local => self
                .local
                .selection
                .is_multi()
                .then(|| self.local.selection.len()),
            Side::Remote => self
                .active_session_state()
                .map(|session| &session.pane.selection)
                .filter(|selection| selection.is_multi())
                .map(Selection::len),
        };
        if let Some(count) = multi_count {
            self.report_context_menu_disabled(count, cx);
            return;
        }

        let (session_id, entry) = match side {
            Side::Local => {
                let Some(index) = self.local.entries.iter().position(|e| e.path == path) else {
                    return;
                };
                self.local.selection.select_only(index);
                (None, self.local.entries[index].clone())
            }
            Side::Remote => {
                let Some(session_id) = self.active_session.clone() else {
                    return;
                };
                let Some(session) = self.sessions.get_mut(&session_id) else {
                    return;
                };
                let Some(index) = session.pane.entries.iter().position(|e| e.path == path) else {
                    return;
                };
                session.pane.selection.select_only(index);
                (Some(session_id), session.pane.entries[index].clone())
            }
        };

        self.open_context_menu(
            ContextTarget::File {
                side,
                session_id,
                path: entry.path,
                name: entry.name,
                is_dir: entry.is_dir,
                permissions: entry.permissions,
            },
            position,
            cx,
        );
    }

    pub(super) fn open_rename_file(
        &mut self,
        side: Side,
        session_id: Option<String>,
        path: String,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let input = make_input(window, cx, "新的名称", name, false);
        self.dialog = DialogState::Rename(RenameForm {
            side,
            session_id,
            path,
            name: input,
            error: None,
        });
        cx.notify();
    }

    pub(super) fn open_chmod_file(
        &mut self,
        session_id: String,
        path: String,
        name: String,
        mode: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.dialog = DialogState::Chmod(ChmodForm {
            session_id,
            path,
            name,
            mode: mode.map(|mode| mode & 0o777).unwrap_or(0o644),
        });
        cx.notify();
    }

    pub(super) fn open_file_info(
        &mut self,
        session_id: String,
        path: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.worker.send(BackendCommand::StatRemote {
            session_id,
            path: path.clone(),
        });
        self.dialog = DialogState::FileInfo(FileInfoForm {
            name,
            path,
            loading: true,
            info: None,
            error: None,
        });
        cx.notify();
    }

    pub(super) fn save_rename(&mut self, cx: &mut Context<Self>) {
        let DialogState::Rename(form) = &self.dialog else {
            return;
        };
        let name = form.name.read(cx).value().trim().to_string();
        let side = form.side;
        let session_id = form.session_id.clone();
        let path = form.path.clone();

        if name.is_empty() {
            self.set_rename_error("请填写新的名称", cx);
            return;
        }
        if name.contains('/') || name.contains('\\') {
            self.set_rename_error("名称不能包含路径分隔符", cx);
            return;
        }

        match side {
            Side::Local => {
                let old = PathBuf::from(&path);
                if old.file_name().and_then(|n| n.to_str()) == Some(name.as_str()) {
                    self.dialog = DialogState::None;
                    cx.notify();
                    return;
                }
                let Some(parent) = old.parent() else {
                    self.set_rename_error("无法确定所在目录", cx);
                    return;
                };
                let target = parent.join(&name);
                match std::fs::rename(&old, &target) {
                    Ok(()) => {
                        self.dialog = DialogState::None;
                        self.status = format!("已重命名为 {name}").into();
                        self.status_kind = StatusKind::Success;
                        let dir = self.local.path.clone();
                        self.load_local_dir(dir, cx);
                    }
                    Err(error) => self.set_rename_error(format!("重命名失败：{error}"), cx),
                }
            }
            Side::Remote => {
                let Some(session_id) = session_id else {
                    self.set_rename_error("尚未连接服务器", cx);
                    return;
                };
                let target = join_remote(&remote_parent(&path), &name);
                self.worker.send(BackendCommand::RenameRemote {
                    session_id,
                    from: path,
                    to: target,
                });
                self.dialog = DialogState::None;
                self.status = format!("正在重命名为 {name} ...").into();
                self.status_kind = StatusKind::Info;
                cx.notify();
            }
        }
    }

    pub(super) fn save_chmod(&mut self, cx: &mut Context<Self>) {
        let DialogState::Chmod(form) = &self.dialog else {
            return;
        };
        let session_id = form.session_id.clone();
        let path = form.path.clone();
        let mode = form.mode;

        self.worker.send(BackendCommand::ChmodRemote {
            session_id,
            path,
            mode,
        });
        self.dialog = DialogState::None;
        self.status = format!("正在修改权限为 {} ...", format_mode(mode)).into();
        self.status_kind = StatusKind::Info;
        cx.notify();
    }

    pub(super) fn set_rename_error(
        &mut self,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if let DialogState::Rename(form) = &mut self.dialog {
            form.error = Some(message.into());
        }
        cx.notify();
    }

    pub(super) fn save_group(&mut self, cx: &mut Context<Self>) {
        let DialogState::Group(form) = &self.dialog else {
            return;
        };
        let name = form.name.read(cx).value().trim().to_string();
        let editing_id = form.editing_id.clone();

        if name.is_empty() {
            self.set_group_error("请填写分组名称", cx);
            return;
        }

        if let Some(id) = editing_id {
            if let Some(group) = self.settings.groups.iter_mut().find(|g| g.id == id) {
                group.name = name.clone();
            }
        } else {
            self.settings.groups.push(crate::model::ConnectionGroup {
                id: new_id("group"),
                name: name.clone(),
            });
        }

        self.settings.save();
        self.dialog = DialogState::None;
        self.status = format!("分组“{name}”已保存").into();
        self.status_kind = StatusKind::Success;
        cx.notify();
    }

    pub(super) fn save_connection(&mut self, connect_after: bool, cx: &mut Context<Self>) {
        let DialogState::Connection(form) = &self.dialog else {
            return;
        };

        let name = form.name.read(cx).value().trim().to_string();
        let host = form.host.read(cx).value().trim().to_string();
        let port_text = form.port.read(cx).value().trim().to_string();
        let username = form.username.read(cx).value().trim().to_string();
        let password = form.password.read(cx).value().to_string();
        let key_path = form.key_path.read(cx).value().trim().to_string();
        let passphrase = form.passphrase.read(cx).value().to_string();
        let remote_dir = form.remote_dir.read(cx).value().trim().to_string();
        let use_key = form.use_key;
        let editing_id = form.editing_id.clone();
        let group_id = form.group_id.clone();

        if name.is_empty() {
            self.set_connection_error("请填写连接名称", cx);
            return;
        }
        if host.is_empty() {
            self.set_connection_error("请填写主机地址", cx);
            return;
        }
        if username.is_empty() {
            self.set_connection_error("请填写用户名", cx);
            return;
        }
        if use_key && key_path.is_empty() {
            self.set_connection_error("请选择或填写私钥文件路径", cx);
            return;
        }

        let port = if port_text.is_empty() {
            22
        } else {
            match port_text.parse::<u16>() {
                Ok(port) if port > 0 => port,
                _ => {
                    self.set_connection_error("端口必须是 1-65535 之间的数字", cx);
                    return;
                }
            }
        };

        let Some(group_id) =
            group_id.filter(|id| self.settings.groups.iter().any(|group| &group.id == id))
        else {
            self.set_connection_error("请选择一个分组", cx);
            return;
        };

        let profile = ConnectionProfile {
            id: editing_id.clone().unwrap_or_else(|| new_id("connection")),
            name: name.clone(),
            group_id: Some(group_id),
            host,
            port,
            username,
            auth: if use_key {
                AuthMethod::PrivateKey {
                    path: key_path,
                    passphrase,
                }
            } else {
                AuthMethod::Password { password }
            },
            remote_dir,
        };

        if let Some(id) = editing_id {
            if let Some(existing) = self
                .settings
                .connections
                .iter_mut()
                .find(|connection| connection.id == id)
            {
                *existing = profile.clone();
            }
        } else {
            self.settings.connections.push(profile.clone());
        }

        self.settings.save();
        self.dialog = DialogState::None;
        self.status = format!("连接“{name}”已保存").into();
        self.status_kind = StatusKind::Success;

        if connect_after {
            self.connect_profile(&profile.id, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn set_group_error(
        &mut self,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if let DialogState::Group(form) = &mut self.dialog {
            form.error = Some(message.into());
        }
        cx.notify();
    }

    pub(super) fn set_connection_error(
        &mut self,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if let DialogState::Connection(form) = &mut self.dialog {
            form.error = Some(message.into());
        }
        cx.notify();
    }

    pub(super) fn apply_confirm(&mut self, action: ConfirmAction, cx: &mut Context<Self>) {
        match action {
            ConfirmAction::UploadOverwrite(upload) => {
                self.pending_upload_overwrite.pop_front();
                self.dialog = DialogState::None;
                self.enqueue_upload(upload, cx);
                self.prompt_next_conflict(cx);
                cx.notify();
                return;
            }
            ConfirmAction::DownloadOverwrite(download) => {
                self.pending_download_overwrite.pop_front();
                self.dialog = DialogState::None;
                self.enqueue_download(download, cx);
                self.prompt_next_conflict(cx);
                cx.notify();
                return;
            }
            ConfirmAction::DeleteLocalFile { path, name, is_dir } => {
                let target = PathBuf::from(&path);
                let result = if is_dir {
                    std::fs::remove_dir_all(&target)
                } else {
                    std::fs::remove_file(&target)
                };
                self.dialog = DialogState::None;
                match result {
                    Ok(()) => {
                        self.status = format!("已删除 {name}").into();
                        self.status_kind = StatusKind::Success;
                        let dir = self.local.path.clone();
                        self.load_local_dir(dir, cx);
                    }
                    Err(error) => {
                        self.status = format!("删除 {name} 失败：{error}").into();
                        self.status_kind = StatusKind::Error;
                        cx.notify();
                    }
                }
                return;
            }
            ConfirmAction::DeleteRemoteFile {
                session_id,
                path,
                name,
            } => {
                self.worker
                    .send(BackendCommand::DeleteRemote { session_id, path });
                self.dialog = DialogState::None;
                self.status = format!("正在删除 {name} ...").into();
                self.status_kind = StatusKind::Info;
                cx.notify();
                return;
            }
            ConfirmAction::DeleteConnection(id) => {
                let was_active = self.active_session.as_deref() == Some(id.as_str());
                let had_session = self.sessions.contains_key(&id);
                let was_connecting = self.connecting.contains(&id);
                if had_session || was_connecting {
                    self.worker.send(BackendCommand::Disconnect {
                        session_id: id.clone(),
                    });
                }
                self.sessions.remove(&id);
                self.connecting.remove(&id);
                self.disconnecting.remove(&id);
                self.disconnected_notices.remove(&id);
                if was_active {
                    self.select_fallback_session();
                }
                self.settings
                    .connections
                    .retain(|connection| connection.id != id);
                self.status = "连接已删除".into();
            }
            ConfirmAction::DeleteGroup(id) => {
                let group_name = self
                    .settings
                    .group(&id)
                    .map(|group| group.name.clone())
                    .unwrap_or_default();
                let target = self
                    .settings
                    .groups
                    .iter()
                    .find(|group| group.id != id)
                    .map(|group| (group.id.clone(), group.name.clone()));
                let has_connections = self
                    .settings
                    .connections
                    .iter()
                    .any(|connection| connection.group_id.as_deref() == Some(id.as_str()));

                let Some((target_id, target_name)) = target else {
                    // Keep the last group if it still owns connections:
                    // otherwise those connections would disappear from the UI.
                    if has_connections {
                        let message: SharedString =
                            "这是最后一个分组，请先创建其他分组或删除其中的连接".into();
                        self.status = message.clone();
                        self.status_kind = StatusKind::Error;
                        self.push_toast(ToastKind::Error, message, cx);
                        self.dialog = DialogState::None;
                        cx.notify();
                        return;
                    }
                    self.settings.groups.retain(|group| group.id != id);
                    self.status = format!("分组“{group_name}”已删除").into();
                    self.settings.save();
                    self.status_kind = StatusKind::Info;
                    self.dialog = DialogState::None;
                    cx.notify();
                    return;
                };

                self.settings.groups.retain(|group| group.id != id);
                for connection in &mut self.settings.connections {
                    if connection.group_id.as_deref() == Some(id.as_str()) {
                        connection.group_id = Some(target_id.clone());
                    }
                }
                self.status = if has_connections {
                    format!("分组“{group_name}”已删除，原有连接已移至“{target_name}”").into()
                } else {
                    format!("分组“{group_name}”已删除").into()
                };
            }
        }

        self.settings.save();
        self.status_kind = StatusKind::Info;
        self.dialog = DialogState::None;
        cx.notify();
    }

    pub(super) fn pick_local_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择本地目录".into()),
        });

        cx.spawn_in(window, async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => {
                    let _ = this.update_in(cx, |app, _, cx| {
                        app.status = format!("打开目录选择器失败：{error}").into();
                        app.status_kind = StatusKind::Error;
                        cx.notify();
                    });
                    None
                }
                Err(_) => None,
            };

            if let Some(path) = path {
                let _ = this.update_in(cx, |app, _, cx| app.load_local_dir(path, cx));
            }
        })
        .detach();
    }

    pub(super) fn pick_key_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 SSH 私钥".into()),
        });

        cx.spawn_in(window, async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => {
                    let _ = this.update_in(cx, |app, _, cx| {
                        app.status = format!("打开文件选择器失败：{error}").into();
                        app.status_kind = StatusKind::Error;
                        cx.notify();
                    });
                    None
                }
                Err(_) => None,
            };

            if let Some(path) = path {
                let text = path.to_string_lossy().to_string();
                let _ = this.update_in(cx, move |app, window, cx| {
                    if let DialogState::Connection(form) = &mut app.dialog {
                        form.key_path
                            .update(cx, |state, cx| state.set_value(text, window, cx));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}
