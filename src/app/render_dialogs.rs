use super::widgets::{
    context_menu_item, context_menu_item_disabled, field_label, info_row, labeled,
};
use super::*;

impl RgFtpApp {
    pub(super) fn render_context_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !matches!(self.dialog, DialogState::None) {
            return None;
        }
        let menu = self.context_menu.as_ref()?;
        let colors = cx.theme().colors;

        let mut items = Vec::new();

        match &menu.target {
            ContextTarget::Group { id, name } => {
                items.push(context_menu_item(
                    "ctx-group-new",
                    IconName::Plus,
                    "在此分组新建连接",
                    false,
                    colors,
                    cx.listener({
                        let id = id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            this.open_new_connection(Some(id.clone()), window, cx);
                        }
                    }),
                ));
                items.push(context_menu_item(
                    "ctx-group-edit",
                    IconName::Pencil,
                    "重命名分组",
                    false,
                    colors,
                    cx.listener({
                        let id = id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            this.open_edit_group(&id, window, cx);
                        }
                    }),
                ));
                items.push(context_menu_item(
                    "ctx-group-delete",
                    IconName::Trash,
                    "删除分组",
                    true,
                    colors,
                    cx.listener({
                        let id = id.clone();
                        let name = name.clone();
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            let has_connections = this.settings.connections.iter().any(|connection| {
                                connection.group_id.as_deref() == Some(id.as_str())
                            });
                            let next_group = this
                                .settings
                                .groups
                                .iter()
                                .find(|group| group.id != *id)
                                .map(|group| group.name.clone());
                            match (has_connections, next_group) {
                                (true, Some(next_name)) => {
                                    this.open_confirm(
                                        "删除分组",
                                        format!("确定删除分组“{name}”吗？分组内的连接会移到“{next_name}”。"),
                                        ConfirmAction::DeleteGroup(id.clone()),
                                        cx,
                                    );
                                }
                                (true, None) => {
                                    let message: SharedString =
                                        "这是最后一个分组，请先创建其他分组或删除其中的连接".into();
                                    this.status = message.clone();
                                    this.status_kind = StatusKind::Error;
                                    this.push_toast(ToastKind::Error, message, cx);
                                }
                                (false, _) => {
                                    this.open_confirm(
                                        "删除分组",
                                        format!("确定删除分组“{name}”吗？"),
                                        ConfirmAction::DeleteGroup(id.clone()),
                                        cx,
                                    );
                                }
                            }
                        }
                    }),
                ));
            }
            ContextTarget::File {
                side,
                session_id,
                path,
                name,
                is_dir,
                permissions,
            } => {
                items.push(context_menu_item(
                    "ctx-file-rename",
                    IconName::Pencil,
                    "重命名",
                    false,
                    colors,
                    cx.listener({
                        let side = *side;
                        let session_id = session_id.clone();
                        let path = path.clone();
                        let name = name.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_rename_file(
                                side,
                                session_id.clone(),
                                path.clone(),
                                &name,
                                window,
                                cx,
                            );
                        }
                    }),
                ));

                if *side == Side::Remote
                    && let Some(session_id) = session_id.clone()
                {
                    let permissions = *permissions;

                    let chmod_session = session_id.clone();
                    let chmod_path = path.clone();
                    let chmod_name = name.clone();
                    items.push(context_menu_item(
                        "ctx-file-chmod",
                        IconName::Shield,
                        "修改权限",
                        false,
                        colors,
                        cx.listener(move |this, _, _window, cx| {
                            cx.stop_propagation();
                            this.open_chmod_file(
                                chmod_session.clone(),
                                chmod_path.clone(),
                                chmod_name.clone(),
                                permissions,
                                cx,
                            );
                        }),
                    ));

                    let info_session = session_id.clone();
                    let info_path = path.clone();
                    let info_name = name.clone();
                    items.push(context_menu_item(
                        "ctx-file-info",
                        IconName::Info,
                        "详细信息",
                        false,
                        colors,
                        cx.listener(move |this, _, _window, cx| {
                            cx.stop_propagation();
                            this.open_file_info(
                                info_session.clone(),
                                info_path.clone(),
                                info_name.clone(),
                                cx,
                            );
                        }),
                    ));
                }

                let delete_name = name.clone();
                let delete_message = if *is_dir {
                    format!("确定删除“{name}”及其中的所有内容吗？此操作不可撤销。")
                } else {
                    format!("确定删除“{name}”吗？此操作不可撤销。")
                };
                let action = match (*side, session_id.clone()) {
                    (Side::Local, _) => ConfirmAction::DeleteLocalFile {
                        path: path.clone(),
                        name: delete_name,
                        is_dir: *is_dir,
                    },
                    (Side::Remote, Some(session_id)) => ConfirmAction::DeleteRemoteFile {
                        session_id,
                        path: path.clone(),
                        name: delete_name,
                    },
                    (Side::Remote, None) => return None,
                };
                items.push(context_menu_item(
                    "ctx-file-delete",
                    IconName::Trash,
                    "删除",
                    true,
                    colors,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_confirm("删除文件", delete_message.clone(), action.clone(), cx);
                    }),
                ));
            }
            ContextTarget::Connection { id, name } => {
                let connected = self.sessions.contains_key(id);
                let is_active = self.active_session.as_deref() == Some(id.as_str());

                if connected {
                    if !is_active {
                        items.push(context_menu_item(
                            "ctx-connection-switch",
                            IconName::Plug,
                            "切换到此服务器",
                            false,
                            colors,
                            cx.listener({
                                let id = id.clone();
                                let name = name.clone();
                                move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.context_menu = None;
                                    this.active_session = Some(id.clone());
                                    this.sync_remote_path_input(true, window, cx);
                                    this.status = format!("已切换到 {name}").into();
                                    this.status_kind = StatusKind::Info;
                                    cx.notify();
                                }
                            }),
                        ));
                    }
                    if self.session_is_transferring(id) {
                        items.push(context_menu_item_disabled(
                            "ctx-connection-disconnect",
                            IconName::Unplug,
                            "断开连接（传输中）",
                            colors,
                        ));
                    } else {
                        items.push(context_menu_item(
                            "ctx-connection-disconnect",
                            IconName::Unplug,
                            "断开连接",
                            false,
                            colors,
                            cx.listener({
                                let id = id.clone();
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.context_menu = None;
                                    this.disconnect_session(&id, cx);
                                }
                            }),
                        ));
                    }
                } else {
                    items.push(context_menu_item(
                        "ctx-connection-connect",
                        IconName::Plug,
                        "连接服务器",
                        false,
                        colors,
                        cx.listener({
                            let id = id.clone();
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.context_menu = None;
                                this.connect_profile(&id, cx);
                            }
                        }),
                    ));
                }

                items.push(context_menu_item(
                    "ctx-connection-copy",
                    IconName::Copy,
                    "复制连接",
                    false,
                    colors,
                    cx.listener({
                        let id = id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            this.open_copy_connection(&id, window, cx);
                        }
                    }),
                ));
                items.push(context_menu_item(
                    "ctx-connection-edit",
                    IconName::Pencil,
                    "编辑连接",
                    false,
                    colors,
                    cx.listener({
                        let id = id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            this.open_edit_connection(&id, window, cx);
                        }
                    }),
                ));
                items.push(context_menu_item(
                    "ctx-connection-delete",
                    IconName::Trash,
                    "删除连接",
                    true,
                    colors,
                    cx.listener({
                        let id = id.clone();
                        let name = name.clone();
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            this.open_confirm(
                                "删除连接",
                                format!("确定删除连接“{name}”吗？"),
                                ConfirmAction::DeleteConnection(id.clone()),
                                cx,
                            );
                        }
                    }),
                ));
            }
        }

        let item_count = items.len();
        let max_label_chars = items.iter().map(|(_, chars)| *chars).max().unwrap_or(4);
        let width = (52.0 + max_label_chars as f32 * 14.0).max(132.0);
        let height = 8.0 + item_count as f32 * 32.0;
        let viewport = window.viewport_size();
        let left = menu
            .position
            .x
            .as_f32()
            .clamp(8.0, (viewport.width.as_f32() - width - 8.0).max(8.0));
        let top = menu
            .position
            .y
            .as_f32()
            .clamp(8.0, (viewport.height.as_f32() - height - 8.0).max(8.0));

        let panel = v_flex()
            .id("context-menu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .p_1()
            .gap_0p5()
            .bg(colors.popover)
            .text_color(colors.popover_foreground)
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .children(items.into_iter().map(|(element, _)| element));

        Some(
            div()
                .id("context-menu-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.close_context_menu(cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| this.close_context_menu(cx)),
                )
                .child(panel)
                .into_any_element(),
        )
    }

    pub(super) fn render_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match &self.dialog {
            DialogState::None => None,
            DialogState::Connection(form) => Some(self.render_connection_dialog(form, cx)),
            DialogState::Group(form) => Some(self.render_group_dialog(form, cx)),
            DialogState::Rename(form) => Some(self.render_rename_dialog(form, cx)),
            DialogState::Chmod(form) => Some(self.render_chmod_dialog(form, cx)),
            DialogState::FileInfo(form) => Some(self.render_file_info_dialog(form, cx)),
            DialogState::HostKey(prompt) => Some(self.render_host_key_dialog(prompt, cx)),
            DialogState::Confirm(confirm) => Some(self.render_confirm_dialog(confirm, cx)),
        }
    }

    pub(super) fn render_dialog_shell(
        &self,
        title: &str,
        subtitle: Option<&str>,
        icon: IconName,
        body: AnyElement,
        footer: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;

        let panel = v_flex()
            .id("dialog-panel")
            .w(px(570.0))
            .max_h(px(760.0))
            .bg(colors.popover)
            .text_color(colors.popover_foreground)
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .shadow_lg()
            .overflow_hidden()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .gap_3()
                    .px_5()
                    .py_4()
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .size(px(34.0))
                            .rounded_lg()
                            .bg(colors.primary.opacity(0.12))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(icon).small().text_color(colors.primary)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_0()
                            .child(div().text_base().font_semibold().child(title.to_string()))
                            .when_some(subtitle, |this, subtitle| {
                                this.child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(subtitle.to_string()),
                                )
                            }),
                    )
                    .child(
                        Button::new("dialog-close")
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx))),
                    ),
            )
            .child(
                div()
                    .id("dialog-body-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(colors.border)
                    .child(footer),
            );

        v_flex()
            .id("dialog-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .items_center()
            .justify_center()
            .bg(hsla(0.0, 0.0, 0.0, 0.34))
            // The backdrop floats above the file lists and sidebar. Without
            // this, their hitboxes stay "hovered" through the overlay, so a
            // text selection drag inside a dialog input can start dragging the
            // file/connection row underneath the pointer.
            .occlude()
            .child(panel)
            .into_any_element()
    }

    pub(super) fn render_connection_dialog(
        &self,
        form: &ConnectionForm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let editing = form.editing_id.is_some();

        let group_chips = {
            let mut chips = h_flex().flex_wrap().gap_1();
            if self.settings.groups.is_empty() {
                chips = chips.child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child("还没有分组，请先创建一个分组"),
                );
            }
            for group in &self.settings.groups {
                let selected = form.group_id.as_deref() == Some(group.id.as_str());
                let group_id = group.id.clone();
                chips = chips.child(
                    Button::new(ElementId::Name(format!("group-chip-{}", group.id).into()))
                        .xsmall()
                        .label(group.name.clone())
                        .when(selected, |button| button.primary())
                        .when(!selected, |button| button.secondary())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let DialogState::Connection(form) = &mut this.dialog {
                                form.group_id = Some(group_id.clone());
                                cx.notify();
                            }
                        })),
                );
            }
            chips
        };

        let mut body = v_flex()
            .gap_3()
            .p_5()
            .child(labeled(
                "连接名称",
                Input::new(&form.name).cleanable(true),
                cx,
            ))
            .child(
                v_flex()
                    .gap_1()
                    .child(field_label("分组", colors))
                    .child(group_chips),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(div().flex_1().child(labeled(
                        "主机地址",
                        Input::new(&form.host).cleanable(true),
                        cx,
                    )))
                    .child(
                        div()
                            .w(px(92.0))
                            .child(labeled("端口", Input::new(&form.port), cx)),
                    ),
            )
            .child(labeled(
                "用户名",
                Input::new(&form.username).cleanable(true),
                cx,
            ))
            .child(
                v_flex()
                    .gap_1()
                    .child(field_label("认证方式", colors))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("auth-password")
                                    .xsmall()
                                    .label("密码")
                                    .icon(IconName::Lock)
                                    .when(!form.use_key, |button| button.primary())
                                    .when(form.use_key, |button| button.secondary())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let DialogState::Connection(form) = &mut this.dialog {
                                            form.use_key = false;
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                Button::new("auth-key")
                                    .xsmall()
                                    .label("公钥")
                                    .icon(IconName::Key)
                                    .when(form.use_key, |button| button.primary())
                                    .when(!form.use_key, |button| button.secondary())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let DialogState::Connection(form) = &mut this.dialog {
                                            form.use_key = true;
                                            cx.notify();
                                        }
                                    })),
                            ),
                    ),
            );

        if form.use_key {
            body = body
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(labeled(
                                    "私钥文件",
                                    Input::new(&form.key_path).cleanable(true),
                                    cx,
                                )))
                                .child(
                                    div().pt_5().child(
                                        Button::new("pick-key")
                                            .secondary()
                                            .small()
                                            .icon(IconName::FolderOpen)
                                            .label("选择")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.pick_key_file(window, cx)
                                            })),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child("支持 OpenSSH / PEM 格式，口令留空表示私钥未加密"),
                        ),
                )
                .child(labeled(
                    "私钥口令",
                    Input::new(&form.passphrase).mask_toggle(),
                    cx,
                ));
        } else {
            body = body.child(labeled(
                "密码",
                Input::new(&form.password).mask_toggle(),
                cx,
            ));
        }

        body = body.child(labeled(
            "远程目录",
            Input::new(&form.remote_dir).cleanable(true),
            cx,
        ));

        if let Some(error) = &form.error {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(colors.danger)
                    .child(error.clone()),
            );
        }

        let footer = h_flex()
            .gap_2()
            .child(
                Button::new("connection-cancel")
                    .ghost()
                    .small()
                    .label("取消")
                    .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx))),
            )
            .child(
                Button::new("connection-save")
                    .secondary()
                    .small()
                    .label("保存")
                    .on_click(cx.listener(|this, _, _, cx| this.save_connection(false, cx))),
            )
            .child(
                Button::new("connection-save-connect")
                    .primary()
                    .small()
                    .icon(IconName::Plug)
                    .label("保存并连接")
                    .on_click(cx.listener(|this, _, _, cx| this.save_connection(true, cx))),
            )
            .into_any_element();

        self.render_dialog_shell(
            if form.copying {
                "复制连接"
            } else if editing {
                "编辑连接"
            } else {
                "新建连接"
            },
            Some("密码或 SSH 公钥登录"),
            IconName::Server,
            body.into_any_element(),
            footer,
            cx,
        )
    }

    pub(super) fn render_rename_dialog(
        &self,
        form: &RenameForm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;

        let mut body = v_flex()
            .gap_3()
            .p_5()
            .child(labeled(
                "新的名称",
                Input::new(&form.name).cleanable(true),
                cx,
            ))
            .child(div().text_xs().text_color(colors.muted_foreground).child(
                if form.side == Side::Local {
                    "重命名本地文件或文件夹"
                } else {
                    "重命名服务器上的文件或文件夹"
                },
            ));

        if let Some(error) = &form.error {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(colors.danger)
                    .child(error.clone()),
            );
        }

        let footer = h_flex()
            .gap_2()
            .child(
                Button::new("rename-cancel")
                    .ghost()
                    .small()
                    .label("取消")
                    .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx))),
            )
            .child(
                Button::new("rename-save")
                    .primary()
                    .small()
                    .label("重命名")
                    .on_click(cx.listener(|this, _, _, cx| this.save_rename(cx))),
            )
            .into_any_element();

        self.render_dialog_shell(
            "重命名",
            Some("输入新的文件或文件夹名称"),
            IconName::Pencil,
            body.into_any_element(),
            footer,
            cx,
        )
    }

    pub(super) fn render_chmod_dialog(
        &self,
        form: &ChmodForm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let view = cx.entity();

        let rows = [("所有者", 6u32), ("用户组", 3u32), ("其他", 0u32)];
        let mut permissions = v_flex().gap_2();
        for (label, shift) in rows {
            let mut row = h_flex().gap_4().items_center();
            row = row.child(
                div()
                    .w(px(72.0))
                    .text_sm()
                    .text_color(colors.foreground)
                    .child(label),
            );
            for (bit, name) in [(4u32, "可读"), (2u32, "可写"), (1u32, "可执行")] {
                let mask = bit << shift;
                let checked = form.mode & mask != 0;
                let checkbox_view = view.clone();
                row = row.child(
                    Checkbox::new(ElementId::Name(format!("chmod-{shift}-{bit}").into()))
                        .checked(checked)
                        .label(name)
                        .on_click(move |checked: &bool, _, cx| {
                            let checked = *checked;
                            checkbox_view.update(cx, |this, cx| {
                                if let DialogState::Chmod(form) = &mut this.dialog {
                                    if checked {
                                        form.mode |= mask;
                                    } else {
                                        form.mode &= !mask;
                                    }
                                    cx.notify();
                                }
                            });
                        }),
                );
            }
            permissions = permissions.child(row);
        }

        let body = v_flex()
            .gap_3()
            .p_5()
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(format!("文件：{}", form.name)),
            )
            .child(permissions)
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(format!(
                        "当前权限：{}（{}）",
                        format_mode(form.mode),
                        format_mode_symbolic(form.mode)
                    )),
            )
            .into_any_element();

        let footer = h_flex()
            .gap_2()
            .child(
                Button::new("chmod-cancel")
                    .ghost()
                    .small()
                    .label("取消")
                    .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx))),
            )
            .child(
                Button::new("chmod-save")
                    .primary()
                    .small()
                    .label("应用")
                    .on_click(cx.listener(|this, _, _, cx| this.save_chmod(cx))),
            )
            .into_any_element();

        self.render_dialog_shell(
            "修改文件权限",
            Some("勾选所有者、用户组和其他用户的可读 / 可写 / 可执行权限"),
            IconName::Shield,
            body,
            footer,
            cx,
        )
    }

    pub(super) fn render_file_info_dialog(
        &self,
        form: &FileInfoForm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let mono = cx.theme().mono_font_family.clone();

        let mut body = v_flex().gap_3().p_5();

        if form.loading {
            body = body.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Spinner::new().small().color(colors.primary))
                    .child(
                        div()
                            .text_sm()
                            .text_color(colors.muted_foreground)
                            .child(format!("正在读取 {} 的文件信息...", form.name)),
                    ),
            );
        } else if let Some(error) = &form.error {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(colors.danger)
                    .child(format!("{}：{error}", form.name)),
            );
        } else if let Some(info) = &form.info {
            let size = if info.kind == "目录" {
                "—".to_string()
            } else {
                format!("{}（{} 字节）", format_size(info.size), info.size)
            };
            let permissions = match info.permissions {
                Some(mode) => format!("{}（{}）", format_mode(mode), format_mode_symbolic(mode)),
                None => "服务器未提供".to_string(),
            };
            let owner = match (&info.user, info.uid) {
                (Some(user), Some(uid)) => format!("{user}（uid {uid}）"),
                (Some(user), None) => user.clone(),
                (None, Some(uid)) => format!("uid {uid}"),
                (None, None) => "服务器未提供".to_string(),
            };
            let group = match (&info.group, info.gid) {
                (Some(group), Some(gid)) => format!("{group}（gid {gid}）"),
                (Some(group), None) => group.clone(),
                (None, Some(gid)) => format!("gid {gid}"),
                (None, None) => "服务器未提供".to_string(),
            };

            body = body
                .child(info_row("名称", info.name.clone(), false, colors, &mono))
                .child(info_row("路径", info.path.clone(), true, colors, &mono))
                .child(info_row("类型", info.kind.clone(), false, colors, &mono))
                .child(info_row("大小", size, false, colors, &mono))
                .child(info_row("权限", permissions, true, colors, &mono))
                .child(info_row("所属用户", owner, false, colors, &mono))
                .child(info_row("所属用户组", group, false, colors, &mono))
                .child(info_row(
                    "最后修改时间",
                    format_time(info.modified),
                    false,
                    colors,
                    &mono,
                ))
                .child(info_row(
                    "最后访问时间",
                    format_time(info.accessed),
                    false,
                    colors,
                    &mono,
                ));
        }

        let footer = h_flex().gap_2().child(
            Button::new("file-info-close")
                .primary()
                .small()
                .label("关闭")
                .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx))),
        );

        self.render_dialog_shell(
            "详细信息",
            Some("来自服务器的文件属性"),
            IconName::Info,
            body.into_any_element(),
            footer.into_any_element(),
            cx,
        )
    }

    pub(super) fn render_group_dialog(
        &self,
        form: &GroupForm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let editing = form.editing_id.is_some();

        let mut body = v_flex()
            .gap_3()
            .p_5()
            .child(labeled(
                "分组名称",
                Input::new(&form.name).cleanable(true),
                cx,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child("分组只用于整理连接，不会影响服务器上的文件"),
            );

        if let Some(error) = &form.error {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(colors.danger)
                    .child(error.clone()),
            );
        }

        let footer = h_flex()
            .gap_2()
            .child(
                Button::new("group-cancel")
                    .ghost()
                    .small()
                    .label("取消")
                    .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx))),
            )
            .child(
                Button::new("group-save")
                    .primary()
                    .small()
                    .label(if editing {
                        "保存修改"
                    } else {
                        "创建分组"
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.save_group(cx))),
            )
            .into_any_element();

        self.render_dialog_shell(
            if editing {
                "重命名分组"
            } else {
                "新建分组"
            },
            Some("在连接管理器中整理服务器"),
            IconName::FolderPlus,
            body.into_any_element(),
            footer,
            cx,
        )
    }

    pub(super) fn render_host_key_dialog(
        &self,
        prompt: &HostKeyPrompt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let mono = cx.theme().mono_font_family.clone();
        let changed = prompt.previous_fingerprint.is_some();
        let endpoint = format!("{}:{}", prompt.host, prompt.port);
        let profile_name = self
            .settings
            .connection(&prompt.profile_id)
            .map(|profile| profile.name.clone())
            .unwrap_or_else(|| endpoint.clone());

        let message = if changed {
            format!(
                "「{profile_name}」（{endpoint}）提供的服务器主机密钥与上次保存的不一致。\
                 这可能是服务器重装了系统或更换了密钥，也可能是中间人攻击。\
                 请与服务器管理员确认新的指纹后再决定是否继续。"
            )
        } else {
            format!(
                "第一次连接到「{profile_name}」（{endpoint}），无法自动确认服务器身份。\
                 请核对下面的主机密钥指纹，只有确认它属于该服务器时才应继续。"
            )
        };

        let banner = h_flex()
            .gap_2()
            .items_center()
            .p_3()
            .rounded_md()
            .bg(if changed {
                colors.danger.opacity(0.1)
            } else {
                colors.primary.opacity(0.08)
            })
            .child(
                div().flex_shrink_0().child(
                    Icon::new(if changed {
                        IconName::TriangleAlert
                    } else {
                        IconName::Shield
                    })
                    .small()
                    .text_color(if changed {
                        colors.danger
                    } else {
                        colors.primary
                    }),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .text_color(colors.foreground)
                    .child(message),
            );

        let mut body = v_flex()
            .gap_3()
            .p_5()
            .child(banner)
            .child(info_row(
                "主机",
                format!("{}:{}", prompt.host, prompt.port),
                false,
                colors,
                &mono,
            ))
            .child(info_row(
                "密钥类型",
                prompt.key_type.clone(),
                false,
                colors,
                &mono,
            ))
            .child(info_row(
                "SHA256 指纹",
                prompt.fingerprint.clone(),
                true,
                colors,
                &mono,
            ));

        if let Some(previous) = &prompt.previous_fingerprint {
            body = body.child(info_row(
                "已保存指纹",
                previous.clone(),
                true,
                colors,
                &mono,
            ));
        }

        body = body.child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child("选择“信任并保存”后，下次连接该服务器将不再询问。"),
        );

        let request_id = prompt.request_id;
        let reject_id = request_id;
        let once_id = request_id;
        let remember_id = request_id;
        let footer = h_flex()
            .gap_2()
            .child(
                Button::new("host-key-cancel")
                    .ghost()
                    .small()
                    .label("取消连接")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.reject_host_key(reject_id, cx)),
                    ),
            )
            .child(
                Button::new("host-key-once")
                    .secondary()
                    .small()
                    .label("仅本次")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.trust_host_key(once_id, false, cx)),
                    ),
            )
            .child(
                Button::new("host-key-save")
                    .when(changed, |button| button.danger())
                    .when(!changed, |button| button.primary())
                    .small()
                    .icon(if changed {
                        IconName::TriangleAlert
                    } else {
                        IconName::Shield
                    })
                    .label(if changed {
                        "仍然信任并保存"
                    } else {
                        "信任并保存"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.trust_host_key(remember_id, true, cx)
                    })),
            )
            .into_any_element();

        self.render_dialog_shell(
            if changed {
                "主机密钥已更改"
            } else {
                "未知的主机密钥"
            },
            Some("请核对服务器指纹后再继续连接"),
            if changed {
                IconName::TriangleAlert
            } else {
                IconName::Shield
            },
            body.into_any_element(),
            footer,
            cx,
        )
    }

    pub(super) fn render_confirm_dialog(
        &self,
        confirm: &ConfirmDialog,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;

        let body = v_flex()
            .gap_3()
            .p_5()
            .child(
                div()
                    .text_sm()
                    .text_color(colors.foreground)
                    .child(confirm.message.clone()),
            )
            .into_any_element();

        let action = confirm.action.clone();
        let danger = confirm.danger;
        let confirm_label = confirm.confirm_label.clone();
        let confirm_icon = confirm.confirm_icon;
        let footer = h_flex()
            .gap_2()
            .child(
                Button::new("confirm-cancel")
                    .ghost()
                    .small()
                    .label("取消")
                    .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx))),
            )
            .child(
                Button::new("confirm-action")
                    .when(danger, |button| button.danger())
                    .when(!danger, |button| button.primary())
                    .small()
                    .icon(confirm_icon)
                    .label(confirm_label)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.apply_confirm(action.clone(), cx)),
                    ),
            )
            .into_any_element();

        self.render_dialog_shell(
            confirm.title.as_ref(),
            None,
            if danger {
                IconName::TriangleAlert
            } else {
                IconName::Info
            },
            body,
            footer,
            cx,
        )
    }
}
