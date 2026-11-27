use super::widgets::set_drag_block_cursor;
use super::*;

impl RgFtpApp {
    pub(super) fn toggle_group(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.collapsed_groups.remove(&id) {
            self.collapsed_groups.insert(id);
        }
        cx.notify();
    }

    pub(super) fn set_sidebar_drop_target(
        &mut self,
        target: Option<SidebarDropTarget>,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar_drop_target != target {
            self.sidebar_drop_target = target;
            cx.notify();
        }
    }

    /// While a file drag hovers the remote pane without a connected session,
    /// show a not-allowed cursor and a hint instead of silently ignoring the drop.
    pub(super) fn update_remote_drag_state(
        &mut self,
        hovering: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blocked = hovering && self.active_session_state().is_none();
        if blocked {
            cx.set_active_drag_cursor_style(CursorStyle::OperationNotAllowed, window);
            set_drag_block_cursor(true);
        } else if self.remote_drag_blocked {
            // Leaving the pane releases the cursor override we installed above.
            cx.set_active_drag_cursor_style(CursorStyle::Arrow, window);
            set_drag_block_cursor(false);
        }
        if self.remote_drag_blocked != blocked {
            self.remote_drag_blocked = blocked;
            cx.notify();
        }
    }

    pub(super) fn clear_remote_drag_state(&mut self, cx: &mut Context<Self>) {
        if self.remote_drag_blocked {
            self.remote_drag_blocked = false;
            set_drag_block_cursor(false);
            cx.notify();
        }
    }

    /// Applies the pending sidebar drop, if the pointer was released over a
    /// valid insertion point.
    pub(super) fn drop_on_sidebar(&mut self, item: &SidebarDragItem, cx: &mut Context<Self>) {
        let target = self.sidebar_drop_target.take();
        let moved = match (item, target.as_ref()) {
            (
                SidebarDragItem::Group { id, .. },
                Some(SidebarDropTarget::Group {
                    id: target_id,
                    before,
                }),
            ) => self.settings.move_group(id, target_id, *before),
            (
                SidebarDragItem::Connection { id, .. },
                Some(SidebarDropTarget::Connection {
                    id: target_id,
                    before,
                }),
            ) => self.settings.move_connection(id, target_id, *before),
            (
                SidebarDragItem::Connection { id, .. },
                Some(SidebarDropTarget::GroupEnd { group_id }),
            ) => self.settings.move_connection_to_group(id, group_id),
            _ => false,
        };

        if moved {
            self.settings.save();
            self.status = match item {
                SidebarDragItem::Group { .. } => "分组顺序已更新",
                SidebarDragItem::Connection { .. } => "连接顺序已更新",
            }
            .into();
            self.status_kind = StatusKind::Info;
        }
        cx.notify();
    }
}
