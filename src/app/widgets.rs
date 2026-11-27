use super::*;

pub(super) struct DragPreview {
    pub(super) label: SharedString,
    pub(super) is_dir: bool,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;

        h_flex()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(colors.popover)
            .text_color(colors.popover_foreground)
            .border_1()
            .border_color(colors.primary)
            .shadow_md()
            .child(
                Icon::new(if self.is_dir {
                    IconName::Folder
                } else {
                    IconName::File
                })
                .xsmall()
                .text_color(colors.primary),
            )
            .child(
                div()
                    .text_xs()
                    .max_w(px(220.0))
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(self.label.clone()),
            )
    }
}

pub(super) struct SidebarDragPreview {
    pub(super) label: SharedString,
    pub(super) is_group: bool,
}

impl Render for SidebarDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;

        h_flex()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(colors.popover)
            .text_color(colors.popover_foreground)
            .border_1()
            .border_color(colors.primary)
            .shadow_md()
            .child(
                Icon::new(if self.is_group {
                    IconName::FolderOpen
                } else {
                    IconName::Server
                })
                .xsmall()
                .text_color(colors.primary),
            )
            .child(
                div()
                    .text_xs()
                    .max_w(px(220.0))
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(self.label.clone()),
            )
    }
}

pub(super) fn make_input(
    window: &mut Window,
    cx: &mut App,
    placeholder: &str,
    value: &str,
    masked: bool,
) -> Entity<InputState> {
    let placeholder = placeholder.to_string();
    let value = value.to_string();
    cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder);
        if masked {
            state = state.masked(true);
        }
        if !value.is_empty() {
            state = state.default_value(value);
        }
        state
    })
}

pub(super) fn labeled(label: &'static str, input: impl IntoElement, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    v_flex()
        .gap_1()
        .child(field_label(label, colors))
        .child(input)
        .into_any_element()
}

pub(super) fn field_label(
    label: &'static str,
    colors: gpui_kit::component::theme::ThemeColor,
) -> AnyElement {
    div()
        .text_xs()
        .font_medium()
        .text_color(colors.muted_foreground)
        .child(label)
        .into_any_element()
}

/// Filters a directory listing by the hidden-file toggle and the fuzzy
/// search box. Directory rows are kept in the original (sorted) order.
pub(super) fn filter_entries(
    entries: &[FileEntry],
    query: &str,
    show_hidden: bool,
) -> Vec<FileEntry> {
    let query = query.trim();
    entries
        .iter()
        .filter(|entry| show_hidden || !entry.hidden)
        .filter(|entry| query.is_empty() || crate::util::fuzzy_match(&entry.name, query))
        .cloned()
        .collect()
}

/// Splits a dragged remote batch into downloads that can start right away and
/// ones that need an overwrite confirmation because the local target name is
/// already taken.
pub(super) fn partition_download_conflicts(
    target_dir: &Path,
    session_id: &str,
    items: &[DragItem],
) -> (Vec<QueuedDownload>, Vec<QueuedDownload>) {
    let mut ready = Vec::new();
    let mut conflicts = Vec::new();

    for item in items {
        let local = target_dir.join(&item.name);
        let download = QueuedDownload {
            session_id: session_id.to_string(),
            remote: item.path.clone(),
            local: local.clone(),
            name: item.name.clone(),
        };
        if local_target_exists(&local) {
            conflicts.push(download);
        } else {
            ready.push(download);
        }
    }

    (ready, conflicts)
}

/// True when anything already occupies `path`, including a broken symlink.
pub(super) fn local_target_exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

pub(super) fn context_menu_item(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    danger: bool,
    colors: gpui_kit::component::theme::ThemeColor,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> (AnyElement, usize) {
    let label_chars = label.chars().count();
    let element = h_flex()
        .id(id)
        .h(px(32.0))
        .w_full()
        .px_2()
        .gap_2()
        .rounded_sm()
        .text_sm()
        .text_color(if danger {
            colors.danger
        } else {
            colors.foreground
        })
        .hover(move |this| {
            this.bg(if danger {
                colors.danger.opacity(0.12)
            } else {
                colors.secondary_hover
            })
            .text_color(if danger {
                colors.danger
            } else {
                colors.foreground
            })
        })
        .child(Icon::new(icon).xsmall().text_color(if danger {
            colors.danger
        } else {
            colors.muted_foreground
        }))
        .child(label)
        .on_click(handler)
        .into_any_element();
    (element, label_chars)
}

pub(super) fn context_menu_item_disabled(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    colors: gpui_kit::component::theme::ThemeColor,
) -> (AnyElement, usize) {
    let label_chars = label.chars().count();
    let element = h_flex()
        .id(id)
        .h(px(32.0))
        .w_full()
        .px_2()
        .gap_2()
        .rounded_sm()
        .text_sm()
        .opacity(0.45)
        .cursor_not_allowed()
        .text_color(colors.muted_foreground)
        .child(Icon::new(icon).xsmall().text_color(colors.muted_foreground))
        .child(label)
        .into_any_element();
    (element, label_chars)
}

pub(super) fn info_row(
    label: &'static str,
    value: String,
    monospace: bool,
    colors: gpui_kit::component::theme::ThemeColor,
    mono_font: &SharedString,
) -> AnyElement {
    let value_style = div().flex_1().min_w_0().text_sm().child(value);
    let value_style = if monospace {
        value_style
            .text_xs()
            .font_family(mono_font.clone())
            .text_color(colors.foreground)
    } else {
        value_style.text_color(colors.foreground)
    };

    h_flex()
        .gap_3()
        .items_start()
        .child(
            div()
                .w(px(104.0))
                .flex_shrink_0()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(label),
        )
        .child(value_style)
        .into_any_element()
}

pub(super) fn render_pane_error(
    message: &str,
    color: Hsla,
    colors: gpui_kit::component::theme::ThemeColor,
) -> AnyElement {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .p_4()
        .child(
            Icon::new(IconName::CircleAlert)
                .size(px(30.0))
                .text_color(color),
        )
        .child(
            div()
                .max_w(px(360.0))
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(message.to_string()),
        )
        .into_any_element()
}

/// Forces the OS cursor while a file drag is in progress on Windows.
///
/// GPUI skips platform cursor updates while the mouse is captured (which is the
/// case during a drag), so the not-allowed cursor has to be applied directly.
pub(super) fn set_drag_block_cursor(blocked: bool) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{IDC_ARROW, IDC_NO, LoadCursorW, SetCursor};
        let cursor_name = if blocked { IDC_NO } else { IDC_ARROW };
        unsafe {
            if let Ok(cursor) = LoadCursorW(None, cursor_name) {
                SetCursor(Some(cursor));
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = blocked;
    }
}

pub(super) fn render_empty_pane(
    icon: IconName,
    title: &'static str,
    hint: &'static str,
    colors: gpui_kit::component::theme::ThemeColor,
) -> AnyElement {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .child(
            Icon::new(icon)
                .size(px(34.0))
                .text_color(colors.muted_foreground),
        )
        .child(div().text_sm().font_medium().child(title))
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(hint),
        )
        .into_any_element()
}

pub(super) fn render_file_row(
    side: Side,
    index: usize,
    entry: &FileEntry,
    selected: bool,
    drag: FileDrag,
    view: Entity<RgFtpApp>,
    cx: &mut App,
) -> AnyElement {
    let colors = cx.theme().colors;

    let click_view = view.clone();
    let menu_view = view.clone();
    let menu_path = entry.path.clone();
    let row = h_flex()
        .id(match side {
            Side::Local => ("local-file", index),
            Side::Remote => ("remote-file", index),
        })
        .h(px(30.0))
        .w_full()
        .pl_2()
        .pr_5()
        .gap_2()
        .rounded_sm()
        .cursor_pointer()
        .when(selected, |this| this.bg(colors.list_active))
        .hover(|this| this.bg(colors.list_hover))
        .child(
            Icon::new(if entry.is_dir {
                IconName::Folder
            } else {
                IconName::File
            })
            .small()
            .text_color(if entry.is_dir {
                colors.primary
            } else {
                colors.muted_foreground
            }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(entry.name.clone()),
        )
        .child(
            div()
                .w(px(82.0))
                .flex_shrink_0()
                .text_xs()
                .text_right()
                .text_color(colors.muted_foreground)
                .child(if entry.is_dir {
                    "—".to_string()
                } else {
                    format_size(entry.size)
                }),
        )
        .child(
            div()
                .w(px(118.0))
                .flex_shrink_0()
                .text_xs()
                .text_right()
                .text_color(colors.muted_foreground)
                .child(format_time(entry.modified)),
        )
        .on_click(move |event, _window, cx| {
            let click_count = event.click_count();
            let modifiers = event.modifiers();
            let shift = modifiers.shift;
            let toggle = modifiers.secondary(cx);
            click_view.update(cx, |app, cx| {
                app.on_entry_click(side, index, click_count, shift, toggle, cx);
            });
        })
        .on_mouse_down(MouseButton::Right, move |event, _, cx| {
            let position = event.position;
            menu_view.update(cx, |app, cx| {
                app.open_file_context_menu(side, menu_path.clone(), position, cx);
            });
        })
        .on_drag(drag, |payload, _offset, _window, cx| {
            let label = payload.label();
            let is_dir = payload.all_dirs();
            cx.new(|_| DragPreview { label, is_dir })
        });

    row.into_any_element()
}
