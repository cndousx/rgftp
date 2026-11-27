use super::widgets::{SidebarDragPreview, render_empty_pane, render_file_row, render_pane_error};
use super::*;

impl RgFtpApp {
    pub(super) fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        // While a switch is playing, flip the icon to the theme being entered
        // right away so the button feels responsive.
        let dark = self.theme_transition.as_ref().map_or_else(
            || cx.theme().mode.is_dark(),
            |transition| transition.target.is_dark(),
        );
        let is_macos = cfg!(target_os = "macos");
        // `muted_foreground` is fairly dim on the dark title bar, which makes the
        // thin window-control glyphs hard to read. Brighten them in dark mode.
        let control_fg = if dark {
            colors.foreground.opacity(0.85)
        } else {
            colors.muted_foreground
        };
        // Native platforms ask the window whether it may close, but the custom
        // title bar on other platforms removes the window directly.
        let can_close = !self.has_transfer_tasks();
        let close_view = cx.weak_entity();

        let control_button =
            |id: &'static str, icon: IconName, area: WindowControlArea, close: bool| {
                let hover_bg = if close {
                    colors.danger
                } else {
                    colors.secondary_hover
                };
                let hover_fg = if close {
                    // `danger_foreground` is a dark red in the dark theme, which
                    // leaves the close glyph barely visible on the red hover
                    // background. Plain white reads clearly in both themes.
                    white()
                } else {
                    colors.foreground
                };

                div()
                    .id(id)
                    .h_full()
                    .w(px(46.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(control_fg)
                    .window_control_area(area)
                    .hover(move |this| this.bg(hover_bg).text_color(hover_fg))
                    .when(!cfg!(target_os = "windows"), |this| {
                        let close_view = close_view.clone();
                        this.on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            match area {
                                WindowControlArea::Min => window.minimize_window(),
                                WindowControlArea::Max => window.zoom_window(),
                                WindowControlArea::Close => {
                                    if can_close {
                                        window.remove_window();
                                    } else {
                                        let _ = close_view.update(cx, |app, cx| {
                                            app.push_toast(
                                                ToastKind::Error,
                                                "传输进行中，暂时无法关闭窗口",
                                                cx,
                                            );
                                        });
                                    }
                                }
                                WindowControlArea::Drag => {}
                            }
                        })
                    })
                    .child(Icon::new(icon).small())
                    .into_any_element()
            };

        let drag_area = h_flex()
            .id("titlebar-drag")
            .h_full()
            .flex_1()
            .min_w_0()
            .gap_3()
            .window_control_area(WindowControlArea::Drag)
            .when(!cfg!(target_os = "windows"), |this| {
                this.on_double_click(|_, window, _| window.zoom_window())
            })
            .child(
                img(APP_ICON_IMAGE.clone())
                    .size(px(30.0))
                    .object_fit(ObjectFit::Contain)
                    .flex_shrink_0(),
            )
            .child(
                v_flex()
                    .gap_0()
                    .child(div().text_sm().font_semibold().child("RGFTP"))
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child("SFTP 文件传输"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground.opacity(0.7))
                                    .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                            ),
                    ),
            )
            .child(div().flex_1());

        let mut controls = h_flex().h_full().flex_shrink_0();
        if !is_macos {
            controls = controls
                .child(control_button(
                    "window-minimize",
                    IconName::WindowMinimize,
                    WindowControlArea::Min,
                    false,
                ))
                .child(control_button(
                    "window-maximize",
                    if window.is_maximized() {
                        IconName::WindowRestore
                    } else {
                        IconName::WindowMaximize
                    },
                    WindowControlArea::Max,
                    false,
                ))
                .child(control_button(
                    "window-close",
                    IconName::WindowClose,
                    WindowControlArea::Close,
                    true,
                ));
        }

        h_flex()
            .h(px(48.0))
            .w_full()
            .flex_shrink_0()
            .pl(if is_macos { px(80.0) } else { px(12.0) })
            .bg(colors.background)
            .border_b_1()
            .border_color(colors.border)
            .child(drag_area)
            .child(
                Button::new("theme-toggle")
                    .ghost()
                    .small()
                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                    .tooltip(if dark {
                        "切换到浅色主题"
                    } else {
                        "切换到深色主题"
                    })
                    .on_click(
                        cx.listener(|this, event: &gpui_kit::ClickEvent, window, cx| {
                            let position = event.position();
                            this.toggle_theme(
                                f32::from(position.x),
                                f32::from(position.y),
                                window,
                                cx,
                            );
                        }),
                    ),
            )
            .child(controls)
            .into_any_element()
    }

    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;

        let groups: Vec<(String, String, Vec<ConnectionProfile>)> = self
            .settings
            .groups
            .iter()
            .map(|group| {
                (
                    group.id.clone(),
                    group.name.clone(),
                    self.settings
                        .connections
                        .iter()
                        .filter(|connection| {
                            connection.group_id.as_deref() == Some(group.id.as_str())
                        })
                        .cloned()
                        .collect(),
                )
            })
            .collect();

        let _total_connections = self.settings.connections.len();
        let sidebar_drop_active = cx.has_active_drag();

        let mut list = v_flex().gap_2();

        for (group_id, group_name, connections) in groups {
            let collapsed = self.collapsed_groups.contains(&group_id);
            let count = connections.len();
            let group_drop_before = sidebar_drop_active
                && match self.sidebar_drop_target.as_ref() {
                    Some(SidebarDropTarget::Group { id, before: true }) => id == &group_id,
                    _ => false,
                };
            let group_drop_after = sidebar_drop_active
                && match self.sidebar_drop_target.as_ref() {
                    Some(SidebarDropTarget::Group { id, before: false }) => id == &group_id,
                    _ => false,
                };
            let group_drop_into = sidebar_drop_active
                && match self.sidebar_drop_target.as_ref() {
                    Some(SidebarDropTarget::GroupEnd {
                        group_id: target_group,
                    }) => target_group == &group_id,
                    _ => false,
                };

            let header = h_flex()
                .id(ElementId::Name(format!("group-{group_id}").into()))
                .relative()
                .gap_1()
                .px_2()
                .h(px(32.0))
                .rounded_md()
                .hover(|this| this.bg(colors.sidebar_accent))
                .when(group_drop_into, |this| {
                    this.bg(colors.primary.opacity(0.12))
                })
                .child(
                    Icon::new(if collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .xsmall()
                    .text_color(colors.muted_foreground),
                )
                .child(
                    Icon::new(if collapsed {
                        IconName::FolderClosed
                    } else {
                        IconName::FolderOpen
                    })
                    .xsmall()
                    .text_color(colors.muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_medium()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(group_name.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(count.to_string()),
                )
                .child(
                    Button::new(ElementId::Name(format!("group-add-{group_id}").into()))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Plus)
                        .tooltip("在分组中新建连接")
                        .on_click(cx.listener({
                            let group_id = group_id.clone();
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_new_connection(Some(group_id.clone()), window, cx);
                            }
                        })),
                )
                .when(group_drop_before, |this| {
                    this.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(2.0))
                            .bg(colors.primary),
                    )
                })
                .when(group_drop_after, |this| {
                    this.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(px(2.0))
                            .bg(colors.primary),
                    )
                })
                .when(group_drop_into, |this| {
                    this.child(
                        div()
                            .absolute()
                            .bottom(px(3.0))
                            .left(px(8.0))
                            .right(px(8.0))
                            .h(px(2.0))
                            .rounded_full()
                            .bg(colors.primary),
                    )
                });

            let header = header
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener({
                        let group_id = group_id.clone();
                        let group_name = group_name.clone();
                        move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_context_menu(
                                ContextTarget::Group {
                                    id: group_id.clone(),
                                    name: group_name.clone(),
                                },
                                event.position,
                                cx,
                            );
                        }
                    }),
                )
                .on_click(cx.listener({
                    let group_id = group_id.clone();
                    move |this, event: &ClickEvent, _, cx| {
                        if !event.standard_click() {
                            return;
                        }
                        this.context_menu = None;
                        this.toggle_group(group_id.clone(), cx);
                    }
                }))
                .on_drag_move(cx.listener({
                    let group_id = group_id.clone();
                    move |this, event: &DragMoveEvent<SidebarDragItem>, _, cx| {
                        // Every `on_drag_move` listener in the tree is invoked, so
                        // only react when the pointer is actually over this header.
                        if !event.bounds.contains(&event.event.position) {
                            return;
                        }
                        let before = event.event.position.y < event.bounds.center().y;
                        let target = match event.drag(cx) {
                            SidebarDragItem::Group { id, .. } => {
                                if id == &group_id {
                                    None
                                } else {
                                    let after =
                                        this.settings.normalize_group_drop(id, &group_id, !before);
                                    Some(SidebarDropTarget::Group {
                                        id: group_id.clone(),
                                        before: !after,
                                    })
                                }
                            }
                            SidebarDragItem::Connection { .. } => {
                                Some(SidebarDropTarget::GroupEnd {
                                    group_id: group_id.clone(),
                                })
                            }
                        };
                        this.set_sidebar_drop_target(target, cx);
                    }
                }))
                .on_drop(
                    cx.listener(|this, item: &SidebarDragItem, _, cx| {
                        this.drop_on_sidebar(item, cx)
                    }),
                )
                .on_drag(
                    SidebarDragItem::Group {
                        id: group_id.clone(),
                        name: group_name.clone(),
                    },
                    |payload, _, _, cx| {
                        let label: SharedString = payload.name().to_string().into();
                        let is_group = payload.is_group();
                        cx.new(|_| SidebarDragPreview { label, is_group })
                    },
                )
                .into_any_element();

            list = list.child(header);

            if collapsed {
                continue;
            }

            let mut group_box = v_flex()
                .id(ElementId::Name(format!("group-body-{group_id}").into()))
                .relative()
                .gap_1()
                .pl_5()
                .on_drag_move(cx.listener({
                    let group_id = group_id.clone();
                    move |this, event: &DragMoveEvent<SidebarDragItem>, _, cx| {
                        if !event.bounds.contains(&event.event.position) {
                            return;
                        }
                        // Dropping in the gap or empty space of the group adds
                        // the connection at the end.
                        let target = match event.drag(cx) {
                            SidebarDragItem::Connection { .. } => {
                                Some(SidebarDropTarget::GroupEnd {
                                    group_id: group_id.clone(),
                                })
                            }
                            _ => None,
                        };
                        this.set_sidebar_drop_target(target, cx);
                    }
                }))
                .on_drop(cx.listener(|this, item: &SidebarDragItem, _, cx| {
                    this.drop_on_sidebar(item, cx)
                }));
            if connections.is_empty() {
                group_box = group_box.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child("这个分组还没有连接"),
                );
            }

            for connection in connections {
                let active = self.active_session.as_deref() == Some(connection.id.as_str());
                let connected = self.sessions.contains_key(&connection.id);
                let connecting = self.connecting.contains(&connection.id);
                let transfer_active = self.session_is_transferring(&connection.id);
                let connection_drop_before = sidebar_drop_active
                    && match self.sidebar_drop_target.as_ref() {
                        Some(SidebarDropTarget::Connection { id, before: true }) => {
                            id == &connection.id
                        }
                        _ => false,
                    };
                let connection_drop_after = sidebar_drop_active
                    && match self.sidebar_drop_target.as_ref() {
                        Some(SidebarDropTarget::Connection { id, before: false }) => {
                            id == &connection.id
                        }
                        _ => false,
                    };

                let icon_background = if active || connecting {
                    colors.primary
                } else {
                    colors.secondary
                };
                let icon_color = if active || connecting {
                    colors.primary_foreground
                } else {
                    colors.muted_foreground
                };

                let row = h_flex()
                    .id(ElementId::Name(
                        format!("connection-{}", connection.id).into(),
                    ))
                    .relative()
                    .gap_2()
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .when(active, |this| this.bg(colors.sidebar_accent))
                    .hover(|this| this.bg(colors.sidebar_accent))
                    .child(
                        div()
                            .size(px(26.0))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(icon_background)
                            .child(Icon::new(IconName::Server).xsmall().text_color(icon_color)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(connection.name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(connection.host.clone()),
                            ),
                    )
                    .when(transfer_active, |this| {
                        this.child(
                            div()
                                .id(ElementId::Name(
                                    format!("connection-transfer-{}", connection.id).into(),
                                ))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .tooltip(|window, cx| Tooltip::new("有传输任务").build(window, cx))
                                .child(
                                    Icon::new(IconName::ArrowUpDown)
                                        .xsmall()
                                        .text_color(colors.primary),
                                ),
                        )
                    })
                    .when(connected, |this| {
                        this.child(
                            div()
                                .size(px(8.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(colors.success),
                        )
                    })
                    .when(connection_drop_before, |this| {
                        this.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(px(2.0))
                                .bg(colors.primary),
                        )
                    })
                    .when(connection_drop_after, |this| {
                        this.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(px(2.0))
                                .bg(colors.primary),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener({
                            let id = connection.id.clone();
                            let name = connection.name.clone();
                            move |this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_context_menu(
                                    ContextTarget::Connection {
                                        id: id.clone(),
                                        name: name.clone(),
                                    },
                                    event.position,
                                    cx,
                                );
                            }
                        }),
                    )
                    .on_click(cx.listener({
                        let id = connection.id.clone();
                        let name = connection.name.clone();
                        move |this, event: &ClickEvent, window, cx| {
                            if !event.standard_click() || event.click_count() < 2 {
                                return;
                            }

                            this.context_menu = None;
                            if this.connecting.contains(&id) {
                                return;
                            }

                            if this.sessions.contains_key(&id) {
                                if this.active_session.as_deref() == Some(id.as_str()) {
                                    this.disconnect(cx);
                                } else {
                                    this.active_session = Some(id.clone());
                                    this.sync_remote_path_input(true, window, cx);
                                    this.status = format!("已切换到 {name}").into();
                                    this.status_kind = StatusKind::Info;
                                    cx.notify();
                                }
                            } else {
                                this.connect_profile(&id, cx);
                            }
                        }
                    }))
                    .on_drag_move(cx.listener({
                        let connection_id = connection.id.clone();
                        move |this, event: &DragMoveEvent<SidebarDragItem>, _, cx| {
                            // See the group header: drag move listeners fire for
                            // every element, so filter by the pointer position.
                            if !event.bounds.contains(&event.event.position) {
                                return;
                            }
                            let before = event.event.position.y < event.bounds.center().y;
                            let target = match event.drag(cx) {
                                SidebarDragItem::Connection { id, .. } if id != &connection_id => {
                                    let after = this.settings.normalize_connection_drop(
                                        id,
                                        &connection_id,
                                        !before,
                                    );
                                    Some(SidebarDropTarget::Connection {
                                        id: connection_id.clone(),
                                        before: !after,
                                    })
                                }
                                _ => None,
                            };
                            this.set_sidebar_drop_target(target, cx);
                        }
                    }))
                    .on_drop(cx.listener(|this, item: &SidebarDragItem, _, cx| {
                        this.drop_on_sidebar(item, cx)
                    }))
                    .on_drag(
                        SidebarDragItem::Connection {
                            id: connection.id.clone(),
                            name: connection.name.clone(),
                        },
                        |payload, _, _, cx| {
                            let label: SharedString = payload.name().to_string().into();
                            let is_group = payload.is_group();
                            cx.new(|_| SidebarDragPreview { label, is_group })
                        },
                    );

                group_box = group_box.child(row);
            }

            if group_drop_into {
                group_box = group_box.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(px(8.0))
                        .right(px(8.0))
                        .h(px(2.0))
                        .rounded_full()
                        .bg(colors.primary),
                );
            }

            list = list.child(group_box);
        }

        if self.settings.connections.is_empty() {
            list = list.child(
                v_flex()
                    .mt_4()
                    .mx_2()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::Cloud)
                            .size(px(30.0))
                            .text_color(colors.muted_foreground),
                    )
                    .child(div().text_sm().font_medium().child("还没有保存的连接"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child("新建一个连接，开始传输文件"),
                    ),
            );
        }

        v_flex()
            .w(px(286.0))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(colors.border)
            .bg(colors.sidebar)
            .on_drag_move(
                cx.listener(|this, _: &DragMoveEvent<SidebarDragItem>, _, cx| {
                    // Clear the indicator when the pointer leaves all drop targets.
                    this.set_sidebar_drop_target(None, cx);
                }),
            )
            .child(
                h_flex()
                    .px_3()
                    .pt_4()
                    .pb_2()
                    .gap_2()
                    .child(div().flex_1().text_sm().font_semibold().child("连接管理器"))
                    .child(
                        Button::new("add-group")
                            .ghost()
                            .xsmall()
                            .icon(IconName::FolderPlus)
                            .tooltip("新建分组")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_new_group(window, cx)),
                            ),
                    ),
            )
            .child(
                div().px_3().pb_3().child(
                    Button::new("add-connection")
                        .primary()
                        .small()
                        .icon(IconName::Plus)
                        .label("新建连接")
                        .w_full()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_new_connection(None, window, cx)
                        })),
                ),
            )
            .child(
                v_flex()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .child(list),
            )
            .child(
                v_flex()
                    .gap_1()
                    .px_3()
                    .py_3()
                    .border_t_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child("拖拽文件到另一侧即可传输"),
                    )
                    .child(
                        div()
                            .pt_2()
                            .text_xs()
                            .text_color(colors.muted_foreground.opacity(0.8))
                            .child("Copyright (c) 2026 dousx"),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_main(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;

        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(colors.background)
            .child(self.render_connection_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .gap_3()
                    .p_3()
                    .child(self.render_local_pane(cx))
                    .child(self.render_remote_pane(cx)),
            )
            .child(self.render_status_bar(cx))
            .into_any_element()
    }

    pub(super) fn render_connection_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;

        let mut bar = h_flex()
            .h(px(50.0))
            .px_4()
            .gap_3()
            .flex_shrink_0()
            .border_b_1()
            .border_color(colors.border)
            .bg(colors.background);

        let connecting_name = self
            .connecting
            .iter()
            .next()
            .and_then(|id| self.settings.connection(id))
            .map(|profile| profile.name.clone());

        let transferring = self.active_session_is_transferring();

        if let Some(session) = self.active_session_state() {
            let connected = session.info.clone();
            let session_count = self.sessions.len();
            bar =
                bar.child(div().size(px(8.0)).rounded_full().bg(colors.success))
                    .child(
                        v_flex()
                            .gap_0()
                            .child(div().text_sm().font_medium().child(connected.name.clone()))
                            .child(div().text_xs().text_color(colors.muted_foreground).child(
                                format!(
                                    "{}@{} · 已连接 · 当前 {} 个会话",
                                    connected.username, connected.endpoint, session_count
                                ),
                            )),
                    )
                    .child(div().flex_1())
                    .child(
                        h_flex()
                            .id("disconnect")
                            .h(px(28.0))
                            .px_2p5()
                            .gap_1p5()
                            .rounded_md()
                            .text_sm()
                            .when(transferring, |this| {
                                this.cursor_not_allowed()
                                    .opacity(0.45)
                                    .tooltip(|window, cx| {
                                        Tooltip::new("传输进行中，无法断开连接").build(window, cx)
                                    })
                            })
                            .when(!transferring, |this| {
                                this.cursor_pointer()
                                    .text_color(colors.muted_foreground)
                                    .hover(|this| {
                                        this.bg(colors.danger.opacity(0.14))
                                            .text_color(colors.danger)
                                    })
                                    .active(|this| {
                                        this.bg(colors.danger.opacity(0.22))
                                            .text_color(colors.danger)
                                    })
                            })
                            .child(Icon::new(IconName::Unplug).xsmall())
                            .child("断开")
                            .on_click(cx.listener(|this, _, _, cx| this.disconnect(cx))),
                    );
        } else if let Some(name) = connecting_name {
            bar = bar
                .child(Spinner::new().small().color(colors.primary))
                .child(
                    div()
                        .text_sm()
                        .text_color(colors.muted_foreground)
                        .child(format!("正在连接 {name} ...")),
                )
                .child(div().flex_1());
        } else {
            bar = bar
                .child(
                    Icon::new(IconName::ServerOff)
                        .small()
                        .text_color(colors.muted_foreground),
                )
                .child(
                    v_flex()
                        .gap_0()
                        .child(div().text_sm().font_medium().child("未连接"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child("从左侧选择一个服务器，或者新建连接"),
                        ),
                )
                .child(div().flex_1());
        }

        bar.into_any_element()
    }

    pub(super) fn render_local_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;

        v_flex()
            .id("local-pane")
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .overflow_hidden()
            .drag_over::<FileDrag>(|this, _, _, cx| {
                this.bg(cx.theme().colors.primary.opacity(0.05))
                    .border_color(cx.theme().colors.primary)
            })
            .on_drop(cx.listener(|this, item: &FileDrag, _, cx| {
                this.handle_drop_on_local(item.clone(), cx)
            }))
            .on_drop(cx.listener(|this, _: &ExternalPaths, _, cx| {
                this.status = "请把系统文件拖到右侧远程窗口以上传".into();
                this.status_kind = StatusKind::Info;
                cx.notify();
            }))
            .child(self.render_local_header(cx))
            .child(self.render_local_files(cx))
            .into_any_element()
    }

    pub(super) fn render_local_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let mono = cx.theme().mono_font_family.clone();

        v_flex()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(
                                Icon::new(IconName::HardDrive)
                                    .small()
                                    .text_color(colors.primary),
                            )
                            .child(div().text_sm().font_semibold().child("本地文件")),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("local-up")
                            .ghost()
                            .xsmall()
                            .icon(IconName::ArrowUp)
                            .tooltip("上级目录")
                            .on_click(cx.listener(|this, _, _, cx| this.local_up(cx))),
                    )
                    .child(
                        Button::new("local-home")
                            .ghost()
                            .xsmall()
                            .icon(IconName::House)
                            .tooltip("主目录")
                            .on_click(cx.listener(|this, _, _, cx| this.local_home(cx))),
                    )
                    .child(
                        Button::new("local-pick")
                            .ghost()
                            .xsmall()
                            .icon(IconName::FolderOpen)
                            .tooltip("选择本地目录")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_local_folder(window, cx)
                            })),
                    )
                    .child(
                        Button::new("local-refresh")
                            .ghost()
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .tooltip("刷新")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_local(cx))),
                    ),
            )
            .child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(colors.muted)
                    .text_xs()
                    .font_family(mono)
                    .text_color(colors.muted_foreground)
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(self.local.path.display().to_string()),
            )
            .child(
                Input::new(&self.local_search).cleanable(true).prefix(
                    Icon::new(IconName::Search)
                        .xsmall()
                        .text_color(colors.muted_foreground),
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_local_files(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let entries = self.local.entries.clone();
        let view = cx.entity();
        let selected_indices = Arc::new(self.local.selection.indices.clone());
        let selected_items = Arc::new(self.local.selection.drag_items(Side::Local, &entries));

        if let Some(error) = &self.local.error {
            return render_pane_error(error, colors.danger, colors);
        }

        if entries.is_empty() {
            if !self.local.all_entries.is_empty() && !self.local_query.trim().is_empty() {
                return render_empty_pane(
                    IconName::Search,
                    "没有匹配的文件",
                    "换个关键词，或清空搜索框",
                    colors,
                );
            }
            return render_empty_pane(
                IconName::FolderOpen,
                "这个目录是空的",
                "拖入文件或选择其他目录",
                colors,
            );
        }

        let count = entries.len();
        let list = uniform_list("local-files", count, move |range, _window, cx| {
            range
                .map(|index| {
                    let selected = selected_indices.contains(&index);
                    let drag = if selected && selected_items.len() > 1 {
                        FileDrag {
                            source: Side::Local,
                            items: selected_items.clone(),
                        }
                    } else {
                        FileDrag::single(DragItem::from_entry(Side::Local, &entries[index]))
                    };
                    render_file_row(
                        Side::Local,
                        index,
                        &entries[index],
                        selected,
                        drag,
                        view.clone(),
                        cx,
                    )
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.local_scroll)
        .h_full()
        .w_full();

        v_flex()
            .flex_1()
            .min_h_0()
            .child(self.render_file_columns(colors))
            .child(
                div().relative().flex_1().min_h_0().child(list).child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .w(px(12.0))
                        .child(
                            Scrollbar::vertical(&self.local_scroll)
                                .mode(ScrollbarMode::Always)
                                .viewport_from_layout(),
                        ),
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_remote_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let connected = self.active_session_state().is_some();

        v_flex()
            .id("remote-pane")
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .overflow_hidden()
            .drag_over::<FileDrag>(move |this, _, _, cx| {
                if connected {
                    this.bg(cx.theme().colors.primary.opacity(0.05))
                        .border_color(cx.theme().colors.primary)
                } else {
                    this.bg(cx.theme().colors.danger.opacity(0.06))
                        .border_color(cx.theme().colors.danger)
                }
            })
            .drag_over::<ExternalPaths>(move |this, _, _, cx| {
                if connected {
                    this.bg(cx.theme().colors.primary.opacity(0.05))
                        .border_color(cx.theme().colors.primary)
                } else {
                    this.bg(cx.theme().colors.danger.opacity(0.06))
                        .border_color(cx.theme().colors.danger)
                }
            })
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<FileDrag>, window, cx| {
                    this.update_remote_drag_state(
                        event.bounds.contains(&event.event.position),
                        window,
                        cx,
                    );
                }),
            )
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<ExternalPaths>, window, cx| {
                    this.update_remote_drag_state(
                        event.bounds.contains(&event.event.position),
                        window,
                        cx,
                    );
                }),
            )
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                // A cancelled drag never reaches `on_drop`, so clear the hint as
                // soon as the pointer moves again without an active drag.
                if !cx.has_active_drag() {
                    this.clear_remote_drag_state(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.clear_remote_drag_state(cx)),
            )
            .on_file_drop_exit(cx.listener(|this, _, _, cx| this.clear_remote_drag_state(cx)))
            .on_drop(cx.listener(|this, item: &FileDrag, _, cx| {
                this.handle_drop_on_remote(item.clone(), cx)
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.upload_external_paths(paths.paths().to_vec(), cx)
            }))
            .child(self.render_remote_header(cx))
            .child(self.render_remote_files(cx))
            .into_any_element()
    }

    pub(super) fn render_remote_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let mono = cx.theme().mono_font_family.clone();
        let connected = self.active_session_state().is_some();
        let transferring = self.active_session_is_transferring();
        // A server-side disconnect leaves no active session behind. Show the
        // hint next to the remote pane title so it stays visible without
        // cluttering the sidebar.
        let server_disconnected = self.active_session.is_none()
            && self.connecting.is_empty()
            && !self.disconnected_notices.is_empty();

        let mut title = h_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_1p5()
                    .child(
                        Icon::new(IconName::Server)
                            .small()
                            .text_color(if connected {
                                colors.primary
                            } else {
                                colors.muted_foreground
                            }),
                    )
                    .child(div().text_sm().font_semibold().child("远程服务器"))
                    .when(server_disconnected, |this| {
                        this.child(
                            div()
                                .id("remote-server-disconnected")
                                .flex()
                                .items_center()
                                .tooltip(|window, cx| {
                                    Tooltip::new("服务端已断开连接").build(window, cx)
                                })
                                .child(
                                    Icon::new(IconName::ServerOff)
                                        .xsmall()
                                        .text_color(colors.danger),
                                ),
                        )
                    }),
            )
            .child(div().flex_1());

        if connected {
            title = title
                .child(
                    Button::new("remote-up")
                        .ghost()
                        .xsmall()
                        .icon(IconName::ArrowUp)
                        .tooltip("上级目录")
                        .on_click(cx.listener(|this, _, _, cx| this.remote_up(cx))),
                )
                .child(
                    Button::new("remote-home")
                        .ghost()
                        .xsmall()
                        .icon(IconName::House)
                        .tooltip("登录目录")
                        .on_click(cx.listener(|this, _, _, cx| this.remote_home(cx))),
                )
                .child(
                    Button::new("remote-toggle-hidden")
                        .ghost()
                        .xsmall()
                        .icon(if self.show_hidden_files {
                            IconName::Eye
                        } else {
                            IconName::EyeOff
                        })
                        .tooltip(if self.show_hidden_files {
                            "隐藏以 . 开头的文件"
                        } else {
                            "显示隐藏文件"
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_hidden_files(cx))),
                )
                .child(
                    Button::new("remote-refresh")
                        .ghost()
                        .xsmall()
                        .icon(IconName::RefreshCw)
                        .tooltip("刷新")
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_remote(cx))),
                )
                .child(
                    div()
                        .id("remote-disconnect")
                        .size(px(24.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .text_color(colors.muted_foreground)
                        .when(transferring, |this| {
                            this.cursor_not_allowed()
                                .opacity(0.45)
                                .tooltip(|window, cx| {
                                    Tooltip::new("传输进行中，无法断开连接").build(window, cx)
                                })
                        })
                        .when(!transferring, |this| {
                            this.cursor_pointer()
                                .hover(|this| {
                                    this.bg(colors.danger.opacity(0.16))
                                        .text_color(colors.danger)
                                })
                                .tooltip(|window, cx| Tooltip::new("断开连接").build(window, cx))
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.disconnect(cx)))
                        .child(Icon::new(IconName::Unplug).xsmall()),
                );
        } else {
            title = title
                .child(
                    Button::new("remote-up-disabled")
                        .ghost()
                        .xsmall()
                        .icon(IconName::ArrowUp)
                        .disabled(true),
                )
                .child(
                    Button::new("remote-refresh-disabled")
                        .ghost()
                        .xsmall()
                        .icon(IconName::RefreshCw)
                        .disabled(true),
                );
        }

        v_flex()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(colors.border)
            .child(title)
            .child(
                div().px_2().py_1().rounded_sm().bg(colors.muted).child(
                    Input::new(&self.remote_path)
                        .xsmall()
                        .appearance(false)
                        .font_family(mono)
                        .disabled(!connected),
                ),
            )
            .child(
                Input::new(&self.remote_search).cleanable(true).prefix(
                    Icon::new(IconName::Search)
                        .xsmall()
                        .text_color(colors.muted_foreground),
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_remote_files(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;

        let Some(session) = self.active_session_state() else {
            let connecting_name = self
                .connecting
                .iter()
                .next()
                .and_then(|id| self.settings.connection(id))
                .map(|profile| profile.name.clone());
            if let Some(name) = connecting_name {
                return v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(Spinner::new().small().color(colors.primary))
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(format!("正在连接 {name} ...")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child("正在建立 SSH 会话并启动 SFTP"),
                    )
                    .into_any_element();
            }

            if self.remote_drag_blocked {
                return v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        Icon::new(IconName::CircleAlert)
                            .size(px(38.0))
                            .text_color(colors.danger),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(colors.danger)
                            .child("请先连接服务器"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child("拖拽上传前需要先从左侧选择并登录一个服务器"),
                    )
                    .into_any_element();
            }

            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    Icon::new(IconName::Cloud)
                        .size(px(38.0))
                        .text_color(colors.muted_foreground),
                )
                .child(div().text_sm().font_medium().child("还没有连接服务器"))
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child("从左侧选择一个连接，或者新建一个连接"),
                )
                .into_any_element();
        };

        if session.pane.loading {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .child(Spinner::new().small().color(colors.primary))
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child("正在读取远程目录..."),
                )
                .into_any_element();
        }

        if let Some(error) = &session.pane.error {
            return render_pane_error(error, colors.danger, colors);
        }

        if session.pane.entries.is_empty() {
            if !session.pane.all_entries.is_empty() && !self.remote_query.trim().is_empty() {
                return render_empty_pane(
                    IconName::Search,
                    "没有匹配的文件",
                    "换个关键词，或清空搜索框",
                    colors,
                );
            }
            return render_empty_pane(
                IconName::FolderOpen,
                "远程目录是空的",
                "把文件从左侧拖到这里即可上传",
                colors,
            );
        }

        let entries = session.pane.entries.clone();
        let view = cx.entity();
        let selected_indices = Arc::new(session.pane.selection.indices.clone());
        let selected_items = Arc::new(session.pane.selection.drag_items(Side::Remote, &entries));
        let count = entries.len();

        let list = uniform_list("remote-files", count, move |range, _window, cx| {
            range
                .map(|index| {
                    let selected = selected_indices.contains(&index);
                    let drag = if selected && selected_items.len() > 1 {
                        FileDrag {
                            source: Side::Remote,
                            items: selected_items.clone(),
                        }
                    } else {
                        FileDrag::single(DragItem::from_entry(Side::Remote, &entries[index]))
                    };
                    render_file_row(
                        Side::Remote,
                        index,
                        &entries[index],
                        selected,
                        drag,
                        view.clone(),
                        cx,
                    )
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&session.scroll)
        .h_full()
        .w_full();

        v_flex()
            .flex_1()
            .min_h_0()
            .child(self.render_file_columns(colors))
            .child(
                div().relative().flex_1().min_h_0().child(list).child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .w(px(12.0))
                        .child(
                            Scrollbar::vertical(&session.scroll)
                                .mode(ScrollbarMode::Always)
                                .viewport_from_layout(),
                        ),
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_file_columns(
        &self,
        colors: gpui_kit::component::theme::ThemeColor,
    ) -> AnyElement {
        h_flex()
            .h(px(26.0))
            .pl_2()
            .pr_5()
            .gap_2()
            .flex_shrink_0()
            .border_b_1()
            .border_color(colors.border)
            .bg(colors.list_head)
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(div().flex_1().child("名称"))
            .child(div().w(px(82.0)).flex_shrink_0().text_right().child("大小"))
            .child(
                div()
                    .w(px(118.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("修改时间"),
            )
            .into_any_element()
    }

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let status_bg: Hsla = theme_anim::mix_color(
            rgb(0xf8f8f8).into(),
            rgb(0x2e2e2e).into(),
            self.theme_darkness(cx),
        );

        let active_transfer = self.transfer.as_ref().filter(|transfer| {
            self.active_session.as_deref() == Some(transfer.session_id.as_str())
        });
        let queued = self.active_transfer_queue();

        v_flex()
            .flex_shrink_0()
            .border_t_1()
            .border_color(colors.status_bar_border)
            .bg(status_bg)
            .when_some(active_transfer, |this, transfer| {
                this.child(self.render_transfer_row(transfer, cx))
            })
            .when(!queued.is_empty(), |this| {
                this.child(self.render_transfer_queue(queued, cx))
            })
            .into_any_element()
    }

    pub(super) fn render_transfer_row(
        &self,
        transfer: &TransferView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let accent = if transfer.cancelled {
            colors.muted_foreground
        } else if transfer.done && !transfer.ok {
            colors.danger
        } else {
            colors.primary
        };
        let pct = if transfer.done && !transfer.cancelled {
            100.0
        } else if transfer.total == 0 {
            0.0
        } else {
            (transfer.transferred as f64 / transfer.total as f64 * 100.0) as f32
        };

        h_flex()
            .h(px(42.0))
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(colors.status_bar_border)
            .child(
                Icon::new(match transfer.direction {
                    Direction::Upload => IconName::Upload,
                    Direction::Download => IconName::Download,
                })
                .small()
                .text_color(accent),
            )
            .child(
                div()
                    .w(px(180.0))
                    .flex_shrink_0()
                    .text_xs()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(format!("{} {}", transfer.direction.label(), transfer.name)),
            )
            .child(
                div().flex_1().child(
                    Progress::new("transfer-progress")
                        .value(pct)
                        .small()
                        .color(accent),
                ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_left()
                            .text_color(colors.muted_foreground)
                            .child(if transfer.done || transfer.cancelling {
                                String::new()
                            } else {
                                format_speed(transfer.speed)
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_left()
                            .whitespace_nowrap()
                            .text_color(colors.muted_foreground)
                            .child(if transfer.done {
                                transfer.message.clone()
                            } else if transfer.cancelling {
                                "正在取消...".to_string()
                            } else {
                                format_progress(transfer.transferred, transfer.total)
                            }),
                    ),
            )
            .when(!transfer.done, |this| {
                this.child(
                    div()
                        .id("cancel-transfer")
                        .size(px(24.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .cursor_pointer()
                        .text_color(colors.muted_foreground)
                        .when(transfer.cancelling, |this| this.opacity(0.45))
                        .hover(|this| {
                            this.bg(colors.danger.opacity(0.16))
                                .text_color(colors.danger)
                        })
                        .tooltip(|window, cx| Tooltip::new("取消当前传输").build(window, cx))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_current_transfer(cx)))
                        .child(Icon::new(IconName::X).xsmall()),
                )
            })
            .into_any_element()
    }

    /// Queued transfers that belong to the session currently shown, so one
    /// server never shows another server's waiting tasks.
    pub(super) fn active_transfer_queue(&self) -> Vec<QueuedTransfer> {
        let Some(active_id) = self.active_session.as_deref() else {
            return Vec::new();
        };
        self.transfer_queue
            .iter()
            .filter(|queued| queued.request.session_id() == active_id)
            .cloned()
            .collect()
    }

    /// Lists the transfers waiting behind the active one. At most three rows
    /// are visible; more than that scrolls.
    pub(super) fn render_transfer_queue(
        &self,
        items: Vec<QueuedTransfer>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let count = items.len();
        let visible_rows = count.min(3);
        let row_height = 30.0_f32;
        let view = cx.entity();

        let list = uniform_list("transfer-queue", count, move |range, _window, _cx| {
            range
                .map(|index| {
                    let item = &items[index];
                    let queue_id = item.queue_id;
                    let direction = item.request.direction();
                    let name = item.request.name().to_string();
                    let view = view.clone();

                    h_flex()
                        .id(("transfer-queue-row", queue_id))
                        .h(px(row_height))
                        .w_full()
                        .pl_3()
                        .pr(px(16.0))
                        .gap_3()
                        .border_b_1()
                        .border_color(colors.status_bar_border)
                        .child(
                            Icon::new(match direction {
                                Direction::Upload => IconName::Upload,
                                Direction::Download => IconName::Download,
                            })
                            .xsmall()
                            .text_color(colors.muted_foreground),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(format!("{} {}", direction.label(), name)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child("等待中"),
                        )
                        .child(
                            div()
                                .id(("cancel-queued-transfer", queue_id))
                                .size(px(22.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_md()
                                .cursor_pointer()
                                .text_color(colors.muted_foreground)
                                .hover(|this| {
                                    this.bg(colors.danger.opacity(0.16))
                                        .text_color(colors.danger)
                                })
                                .tooltip(|window, cx| {
                                    Tooltip::new("取消此传输任务").build(window, cx)
                                })
                                .on_click(move |_, _, cx| {
                                    view.update(cx, |app, cx| {
                                        app.cancel_queued_transfer(queue_id, cx);
                                    });
                                })
                                .child(Icon::new(IconName::X).xsmall()),
                        )
                        .into_any_element()
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.transfer_queue_scroll)
        .h_full()
        .w_full();

        v_flex()
            .flex_shrink_0()
            .w_full()
            .child(
                h_flex()
                    .h(px(24.0))
                    .px_3()
                    .border_b_1()
                    .border_color(colors.status_bar_border)
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(format!("等待传输（{count}）")),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(row_height * visible_rows as f32))
                    .child(list)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .bottom_0()
                            .w(px(12.0))
                            .child(
                                Scrollbar::vertical(&self.transfer_queue_scroll)
                                    .mode(ScrollbarMode::Always)
                                    .viewport_from_layout(),
                            ),
                    ),
            )
            .into_any_element()
    }
}
