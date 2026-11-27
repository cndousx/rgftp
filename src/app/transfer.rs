use super::widgets::partition_download_conflicts;
use super::*;

impl RgFtpApp {
    pub(super) fn cancel_current_transfer(&mut self, cx: &mut Context<Self>) {
        let Some(transfer) = &mut self.transfer else {
            return;
        };
        if transfer.done || transfer.cancelling {
            return;
        }

        transfer.cancelling = true;
        let name = transfer.name.clone();
        let direction = transfer.direction;
        self.worker.cancel_current_transfer();
        self.status = format!("正在取消{}：{name}", direction.label()).into();
        self.status_kind = StatusKind::Info;
        cx.notify();
    }

    /// True when the current remote listing already contains `name`.
    pub(super) fn remote_has_entry(&self, session_id: &str, name: &str) -> bool {
        self.sessions.get(session_id).is_some_and(|session| {
            session
                .pane
                .all_entries
                .iter()
                .any(|entry| entry.name == name)
        })
    }

    /// Adds a transfer to the queue, or starts it immediately when idle.
    pub(super) fn enqueue_transfer(&mut self, request: TransferRequest, cx: &mut Context<Self>) {
        if self.transfer.is_some() {
            let direction = request.direction();
            let name = request.name().to_string();
            let queue_id = self.next_queue_id;
            self.next_queue_id += 1;
            let first_in_queue = self.transfer_queue.is_empty();
            self.transfer_queue
                .push_back(QueuedTransfer { queue_id, request });
            self.status = format!("{}已加入队列：{name}", direction.label()).into();
            self.status_kind = StatusKind::Info;
            if first_in_queue {
                self.transfer_queue_scroll
                    .scroll_to_item(0, ScrollStrategy::Top);
                Self::refresh_scrollbar_layout(cx);
            }
            cx.notify();
            return;
        }

        self.start_transfer(request, cx);
    }

    /// Sends one transfer to the worker and shows it in the progress row.
    pub(super) fn start_transfer(&mut self, request: TransferRequest, cx: &mut Context<Self>) {
        let direction = request.direction();
        let name = request.name().to_string();
        let session_id = request.session_id().to_string();
        // The backend assigns the real transfer id with `TransferStarted`; the
        // placeholder lets the progress row appear before that event arrives.
        self.transfer = Some(TransferView::new(session_id, 0, name.clone(), direction, 0));
        self.status = format!("{} {}", direction.label(), name).into();
        self.status_kind = StatusKind::Info;

        match request {
            TransferRequest::Upload {
                session_id,
                local,
                remote,
                name,
            } => {
                self.worker.send(BackendCommand::Upload {
                    session_id,
                    local,
                    remote,
                    display_name: name,
                });
            }
            TransferRequest::Download {
                session_id,
                remote,
                local,
                name,
            } => {
                self.worker.send(BackendCommand::Download {
                    session_id,
                    remote,
                    local,
                    display_name: name,
                });
            }
        }
        cx.notify();
    }

    /// Starts the next queued transfer once the active one finishes.
    pub(super) fn start_next_transfer(&mut self, cx: &mut Context<Self>) {
        if self
            .transfer
            .as_ref()
            .is_some_and(|transfer| !transfer.done)
        {
            return;
        }
        let Some(queued) = self.transfer_queue.pop_front() else {
            return;
        };
        self.start_transfer(queued.request, cx);
    }

    pub(super) fn cancel_queued_transfer(&mut self, queue_id: u64, cx: &mut Context<Self>) {
        let Some(index) = self
            .transfer_queue
            .iter()
            .position(|queued| queued.queue_id == queue_id)
        else {
            return;
        };
        let Some(queued) = self.transfer_queue.remove(index) else {
            return;
        };
        let direction = queued.request.direction();
        let name = queued.request.name().to_string();
        self.status = format!("已取消排队{}：{name}", direction.label()).into();
        self.status_kind = StatusKind::Info;
        self.push_toast(
            ToastKind::Cancel,
            format!("{}已取消：{name}", direction.label()),
            cx,
        );
        cx.notify();
    }

    pub(super) fn enqueue_upload(&mut self, upload: QueuedUpload, cx: &mut Context<Self>) {
        self.enqueue_transfer(
            TransferRequest::Upload {
                session_id: upload.session_id,
                local: upload.local,
                remote: upload.remote,
                name: upload.name,
            },
            cx,
        );
    }

    pub(super) fn enqueue_download(&mut self, download: QueuedDownload, cx: &mut Context<Self>) {
        self.enqueue_transfer(download.into_request(), cx);
    }

    /// Queues uploads that do not collide, then asks about each collision.
    pub(super) fn enqueue_uploads(
        &mut self,
        session_id: String,
        remote_path: String,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let mut ready = Vec::new();
        let mut conflicts = Vec::new();

        for path in paths {
            let name = path_file_name(&path);
            let remote = join_remote(&remote_path, &name);
            let upload = QueuedUpload {
                session_id: session_id.clone(),
                local: path,
                remote,
                name,
            };
            if self.remote_has_entry(&session_id, &upload.name) {
                conflicts.push(upload);
            } else {
                ready.push(upload);
            }
        }

        let added = ready.len();
        for upload in ready {
            self.enqueue_upload(upload, cx);
        }
        self.pending_upload_overwrite.extend(conflicts);

        if added > 0 {
            self.status = format!("已加入 {added} 个上传任务").into();
            self.status_kind = StatusKind::Info;
        }
        self.prompt_next_conflict(cx);
        cx.notify();
    }

    pub(super) fn upload_external_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.clear_remote_drag_state(cx);
        let Some((session_id, remote_path)) = self
            .active_session_state()
            .map(|session| (session.info.profile_id.clone(), session.pane.path.clone()))
        else {
            self.status = "请先连接服务器再上传文件".into();
            self.status_kind = StatusKind::Error;
            self.push_toast(ToastKind::Error, "请先连接服务器再上传文件", cx);
            cx.notify();
            return;
        };

        self.enqueue_uploads(session_id, remote_path, paths, cx);
    }

    pub(super) fn handle_drop_on_remote(&mut self, drag: FileDrag, cx: &mut Context<Self>) {
        self.clear_remote_drag_state(cx);
        if drag.source != Side::Local {
            return;
        }
        let Some((session_id, remote_path)) = self
            .active_session_state()
            .map(|session| (session.info.profile_id.clone(), session.pane.path.clone()))
        else {
            self.status = "请先连接服务器再上传文件".into();
            self.status_kind = StatusKind::Error;
            self.push_toast(ToastKind::Error, "请先连接服务器再上传文件", cx);
            cx.notify();
            return;
        };

        let paths: Vec<PathBuf> = drag
            .items
            .iter()
            .map(|item| PathBuf::from(&item.path))
            .collect();
        if paths.is_empty() {
            return;
        }
        self.enqueue_uploads(session_id, remote_path, paths, cx);
    }

    pub(super) fn handle_drop_on_local(&mut self, drag: FileDrag, cx: &mut Context<Self>) {
        if drag.source != Side::Remote {
            return;
        }
        let Some(session_id) = self
            .active_session_state()
            .map(|session| session.info.profile_id.clone())
        else {
            return;
        };

        if drag.items.is_empty() {
            return;
        }
        let target_dir = self.local.path.clone();
        let (ready, conflicts) =
            partition_download_conflicts(&target_dir, &session_id, &drag.items);

        let added = ready.len();
        for download in ready {
            self.enqueue_download(download, cx);
        }
        self.pending_download_overwrite.extend(conflicts);

        if added > 1 {
            self.status = format!("已加入 {added} 个下载任务").into();
            self.status_kind = StatusKind::Info;
        }
        self.prompt_next_conflict(cx);
        cx.notify();
    }
}
