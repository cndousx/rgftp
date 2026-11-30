use super::widgets::filter_entries;
use super::*;

impl RgFtpApp {
    pub(super) fn handle_backend_event(
        &mut self,
        event: BackendEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            BackendEvent::Connected { profile_id, home } => {
                let Some(profile) = self.settings.connection(&profile_id).cloned() else {
                    return;
                };
                self.connecting.remove(&profile_id);
                self.disconnecting.remove(&profile_id);
                self.disconnected_notices.remove(&profile_id);
                self.sessions.insert(
                    profile_id.clone(),
                    SessionState {
                        info: ConnectedInfo {
                            profile_id: profile_id.clone(),
                            name: profile.name.clone(),
                            endpoint: profile.endpoint(),
                            username: profile.username.clone(),
                        },
                        pane: RemotePane {
                            path: home.clone(),
                            all_entries: Arc::new(Vec::new()),
                            entries: Arc::new(Vec::new()),
                            selection: Selection::default(),
                            loading: true,
                            error: None,
                        },
                        scroll: UniformListScrollHandle::new(),
                        home,
                    },
                );
                self.active_session = Some(profile_id);
                self.status = format!("已连接 {}", profile.endpoint()).into();
                self.status_kind = StatusKind::Success;
            }
            BackendEvent::ConnectFailed { profile_id, error } => {
                let profile_name = self
                    .settings
                    .connection(&profile_id)
                    .map(|profile| profile.name.clone())
                    .unwrap_or_else(|| "服务器".to_string());
                self.connecting.remove(&profile_id);
                self.disconnecting.remove(&profile_id);
                let was_active = self.active_session.as_deref() == Some(profile_id.as_str());
                self.sessions.remove(&profile_id);
                if was_active {
                    self.select_fallback_session();
                }
                let host_key_rejected = error.contains("未信任服务器主机密钥");
                if host_key_rejected {
                    // The user already saw and dismissed the key prompt; do not
                    // report their deliberate cancellation as a failure.
                    self.status = format!("已取消连接 {profile_name}").into();
                    self.status_kind = StatusKind::Info;
                } else {
                    self.status = format!("连接 {profile_name} 失败：{error}").into();
                    self.status_kind = StatusKind::Error;
                    self.push_toast(
                        ToastKind::Error,
                        format!("连接 {profile_name} 失败：{error}"),
                        cx,
                    );
                }
            }
            BackendEvent::HostKeyVerification {
                profile_id,
                request_id,
                host,
                port,
                key_type,
                fingerprint,
                previous_fingerprint,
            } => {
                self.dialog = DialogState::HostKey(HostKeyPrompt {
                    profile_id,
                    request_id,
                    host: host.clone(),
                    port,
                    key_type,
                    fingerprint,
                    previous_fingerprint,
                });
                self.status = format!("等待确认主机密钥：{host}:{port}").into();
                self.status_kind = StatusKind::Info;
            }
            BackendEvent::Listed {
                session_id,
                path,
                entries,
                file_redirect,
            } => {
                let all_entries = Arc::new(entries);
                let visible_entries = Arc::new(filter_entries(
                    &all_entries,
                    &self.remote_query,
                    self.show_hidden_files,
                ));
                if let Some(session) = self.sessions.get_mut(&session_id) {
                    session.pane.path = path;
                    session.pane.all_entries = all_entries;
                    session.pane.entries = visible_entries;
                    session.pane.selection.clear();
                    session.pane.loading = false;
                    session.pane.error = None;
                    session.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                let force_sync =
                    std::mem::take(&mut self.pending_path_jump) || file_redirect.is_some();
                self.sync_remote_path_input(force_sync, window, cx);

                if let Some(name) = file_redirect
                    && self.active_session.as_deref() == Some(session_id.as_str())
                {
                    let message = format!("已跳转到 {name} 文件所在目录");
                    self.status = message.clone().into();
                    self.status_kind = StatusKind::Info;
                    self.push_toast(ToastKind::Success, message, cx);
                }
                Self::refresh_scrollbar_layout(cx);
            }
            BackendEvent::ListFailed {
                session_id,
                path,
                error,
            } => {
                if let Some(session) = self.sessions.get_mut(&session_id) {
                    session.pane.path = path;
                    session.pane.loading = false;
                    session.pane.error = Some(error.clone());
                }
                let force_sync = std::mem::take(&mut self.pending_path_jump);
                self.sync_remote_path_input(force_sync, window, cx);
                if self.active_session.as_deref() == Some(session_id.as_str()) {
                    self.status = error.into();
                    self.status_kind = StatusKind::Error;
                }
            }
            BackendEvent::Disconnected {
                session_id,
                message,
            } => {
                let user_requested = self.disconnecting.remove(&session_id);
                self.connecting.remove(&session_id);
                let was_active = self.active_session.as_deref() == Some(session_id.as_str());
                let removed = self.sessions.remove(&session_id);
                if was_active {
                    self.select_fallback_session();
                }

                if let Some(session) = removed {
                    let name = session.info.name;
                    let summary = if let Some(active_id) = self.active_session.clone() {
                        let active_name = self
                            .sessions
                            .get(&active_id)
                            .map(|session| session.info.name.clone())
                            .unwrap_or_default();
                        format!("{message}：{name}，当前连接 {active_name}")
                    } else {
                        format!("{message}：{name}")
                    };
                    self.status = summary.clone().into();
                    if user_requested {
                        self.status_kind = StatusKind::Info;
                    } else {
                        // The remote side went away on its own: leave a hint on
                        // the sidebar row until the user reconnects.
                        self.status_kind = StatusKind::Error;
                        self.disconnected_notices
                            .insert(session_id.clone(), message.clone().into());
                        self.push_toast(ToastKind::Error, summary, cx);
                    }
                } else if was_active {
                    self.status = message.into();
                    self.status_kind = StatusKind::Info;
                }
            }
            BackendEvent::TransferStarted {
                session_id,
                id,
                name,
                direction,
                total,
            } => {
                self.transfer = Some(TransferView::new(
                    session_id,
                    id,
                    name.clone(),
                    direction,
                    total,
                ));
                self.status = format!("{} {}", direction.label(), name).into();
                self.status_kind = StatusKind::Info;
            }
            BackendEvent::TransferTotal { id, total } => {
                if let Some(transfer) = &mut self.transfer
                    && transfer.id == id
                {
                    transfer.total = total;
                }
            }
            BackendEvent::TransferProgress { id, transferred } => {
                if let Some(transfer) = &mut self.transfer
                    && transfer.id == id
                {
                    let now = Instant::now();
                    let elapsed = now.duration_since(transfer.last_sample).as_secs_f64();
                    let delta = transferred.saturating_sub(transfer.last_bytes);
                    if elapsed >= 0.2 {
                        let sample = delta as f64 / elapsed;
                        transfer.speed = if transfer.speed <= 0.0 {
                            sample
                        } else {
                            transfer.speed * 0.7 + sample * 0.3
                        };
                        transfer.last_sample = now;
                        transfer.last_bytes = transferred;
                    }
                    transfer.transferred = transferred;
                }
            }
            BackendEvent::TransferDone {
                session_id,
                id,
                name,
                direction,
                ok,
                cancelled,
                message,
            } => {
                if let Some(transfer) = &mut self.transfer
                    && transfer.id == id
                {
                    transfer.done = true;
                    transfer.ok = ok;
                    transfer.cancelled = cancelled;
                    transfer.cancelling = false;
                    transfer.message = message.clone();
                    if transfer.total > 0 && !cancelled {
                        transfer.transferred = transfer.total;
                    }
                }

                if cancelled {
                    self.push_toast(
                        ToastKind::Cancel,
                        format!("{}已取消：{}", direction.label(), name),
                        cx,
                    );
                } else if !ok {
                    self.push_toast(
                        ToastKind::Error,
                        format!("{}失败：{}", direction.label(), message),
                        cx,
                    );
                } else {
                    self.push_toast(
                        ToastKind::Success,
                        format!("{}成功：{}", direction.label(), name),
                        cx,
                    );
                }

                // Every outcome is reported by a toast, so the progress row
                // disappears as soon as the transfer finishes. Refresh both
                // panes so partial or completed transfers show up right away,
                // re-applying the current search query and hidden-file setting.
                self.transfer = None;
                let local_path = self.local.path.clone();
                self.load_local_dir(local_path, cx);
                self.refresh_session_remote(&session_id, cx);
                if let Some(active_id) = self.active_session.clone()
                    && active_id != session_id
                {
                    self.refresh_session_remote(&active_id, cx);
                }

                // The next queued task, if any, starts after the refresh
                // requests have been queued, so its listing is up to date.
                self.start_next_transfer(cx);
            }
            BackendEvent::FileOpFinished {
                session_id,
                ok,
                message,
            } => {
                self.status = message.into();
                self.status_kind = if ok {
                    StatusKind::Success
                } else {
                    StatusKind::Error
                };
                if ok {
                    self.refresh_session_remote(&session_id, cx);
                }
            }
            BackendEvent::FileStat { path, result } => {
                if let DialogState::FileInfo(form) = &mut self.dialog
                    && form.path == path
                {
                    form.loading = false;
                    match result {
                        Ok(info) => {
                            form.info = Some(info);
                            form.error = None;
                        }
                        Err(error) => {
                            form.error = Some(error);
                            form.info = None;
                        }
                    }
                }
            }
            BackendEvent::Error { message } => {
                self.status = message.into();
                self.status_kind = StatusKind::Error;
            }
        }

        // Disconnects and session fallbacks change which path is shown even
        // when no listing arrives, so keep the path box in step.
        self.sync_remote_path_input(false, window, cx);
        self.sync_taskbar_progress();
        cx.notify();
    }

    /// Shows a self-dismissing notification in the top-right corner.
    pub(super) fn push_toast(
        &mut self,
        kind: ToastKind,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(ToastItem {
            id,
            message: message.into(),
            kind,
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }

        // Errors usually carry a reason, so leave them on screen long enough
        // to be read.
        let duration = match kind {
            ToastKind::Error => std::time::Duration::from_secs(6),
            _ => std::time::Duration::from_secs(3),
        };

        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |app, cx| {
                app.toasts.retain(|toast| toast.id != id);
                cx.notify();
            });
        })
        .detach();

        cx.notify();
    }

    pub(super) fn render_toasts(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;

        v_flex()
            .id("toasts")
            .absolute()
            .top(px(44.0))
            .right(px(16.0))
            .gap_2()
            .children(self.toasts.iter().map(|toast| {
                // The success / danger colors are saturated mid-tone fills, so
                // a dark ink reads much better than the theme's light
                // `*_foreground`. The cancel toast keeps the muted pairing.
                let dark_ink = hsla(0.0, 0.0, 0.06, 0.95);
                let (bg, fg, icon) = match toast.kind {
                    ToastKind::Success => (colors.success, dark_ink, IconName::CircleCheck),
                    ToastKind::Cancel => (colors.muted, colors.foreground, IconName::CircleX),
                    ToastKind::Error => (colors.danger, dark_ink, IconName::CircleAlert),
                };

                h_flex()
                    .w(px(320.0))
                    .px_3()
                    .py_2()
                    .gap_2()
                    .rounded_md()
                    .bg(bg)
                    .text_color(fg)
                    .shadow_lg()
                    .child(Icon::new(icon).small().text_color(fg))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .child(toast.message.clone()),
                    )
                    .into_any_element()
            }))
            .into_any_element()
    }

    /// Whether `session_id` has a running transfer or tasks waiting in the queue.
    pub(super) fn session_is_transferring(&self, session_id: &str) -> bool {
        self.transfer
            .as_ref()
            .is_some_and(|transfer| transfer.session_id == session_id)
            || self
                .transfer_queue
                .iter()
                .any(|queued| queued.request.session_id() == session_id)
    }

    /// Whether the active session has a transfer running or queued.
    pub(super) fn active_session_is_transferring(&self) -> bool {
        self.active_session
            .as_deref()
            .is_some_and(|session_id| self.session_is_transferring(session_id))
    }

    /// Whether any transfer is running or waiting, across every session.
    pub(super) fn has_transfer_tasks(&self) -> bool {
        self.transfer.is_some() || !self.transfer_queue.is_empty()
    }

    /// Mirrors the running transfer onto the Windows taskbar button, and
    /// removes the overlay once nothing is in flight.
    pub(super) fn sync_taskbar_progress(&self) {
        match &self.transfer {
            Some(transfer) if !transfer.done => {
                crate::taskbar::set_progress(transfer.transferred, transfer.total);
            }
            _ if !self.transfer_queue.is_empty() => {
                crate::taskbar::set_progress(0, 0);
            }
            _ => crate::taskbar::clear(),
        }
    }

    pub(super) fn select_fallback_session(&mut self) {
        self.active_session = self
            .settings
            .connections
            .iter()
            .find(|connection| self.sessions.contains_key(&connection.id))
            .map(|connection| connection.id.clone())
            .or_else(|| self.sessions.keys().next().cloned());
    }

    pub(super) fn active_session_state(&self) -> Option<&SessionState> {
        self.active_session
            .as_ref()
            .and_then(|id| self.sessions.get(id))
    }

    pub(super) fn active_session_state_mut(&mut self) -> Option<&mut SessionState> {
        let id = self.active_session.clone()?;
        self.sessions.get_mut(&id)
    }

    /// `uniform_list` only reports its scroll metrics after the first layout
    /// pass, so request a couple of follow-up frames to let the scrollbar
    /// size its thumb from real viewport and content sizes.
    pub(super) fn refresh_scrollbar_layout(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            for _ in 0..2 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        })
        .detach();
    }
}

impl RgFtpApp {
    pub(super) fn connect_profile(&mut self, profile_id: &str, cx: &mut Context<Self>) {
        let Some(profile) = self.settings.connection(profile_id).cloned() else {
            return;
        };

        let was_active = self.active_session.as_deref() == Some(profile_id);
        self.connecting.insert(profile_id.to_string());
        self.disconnecting.remove(profile_id);
        self.disconnected_notices.remove(profile_id);
        self.sessions.remove(profile_id);
        if was_active {
            self.select_fallback_session();
        }
        self.status = format!("正在连接 {} ...", profile.endpoint()).into();
        self.status_kind = StatusKind::Info;
        self.worker.send(BackendCommand::Connect { profile });
        cx.notify();
    }

    /// Accepts the key from a pending host-key prompt and resumes connecting.
    pub(super) fn trust_host_key(
        &mut self,
        request_id: u64,
        remember: bool,
        cx: &mut Context<Self>,
    ) {
        self.worker
            .respond_host_key(request_id, HostKeyDecision::Trust { remember });
        self.dialog = DialogState::None;
        self.status = if remember {
            "已信任服务器主机密钥，正在连接..."
        } else {
            "已临时信任服务器主机密钥（仅本次连接）"
        }
        .into();
        self.status_kind = StatusKind::Info;
        cx.notify();
    }

    /// Rejects the key from a pending host-key prompt and aborts connecting.
    pub(super) fn reject_host_key(&mut self, request_id: u64, cx: &mut Context<Self>) {
        self.worker
            .respond_host_key(request_id, HostKeyDecision::Reject);
        self.dialog = DialogState::None;
        self.status = "已取消连接：未信任服务器主机密钥".into();
        self.status_kind = StatusKind::Info;
        cx.notify();
    }

    pub(super) fn disconnect_session(&mut self, session_id: &str, cx: &mut Context<Self>) {
        if !self.sessions.contains_key(session_id) {
            return;
        }
        self.connecting.remove(session_id);
        self.disconnecting.insert(session_id.to_string());
        let name = self
            .sessions
            .get(session_id)
            .map(|session| session.info.name.clone())
            .unwrap_or_default();
        self.worker.send(BackendCommand::Disconnect {
            session_id: session_id.to_string(),
        });
        self.status = format!("正在断开 {name}...").into();
        self.status_kind = StatusKind::Info;
        cx.notify();
    }

    pub(super) fn disconnect(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.active_session.clone() else {
            return;
        };
        if self.session_is_transferring(&session_id) {
            self.status = "传输进行中，无法断开连接".into();
            self.status_kind = StatusKind::Error;
            cx.notify();
            return;
        }
        self.disconnect_session(&session_id, cx);
    }
}
