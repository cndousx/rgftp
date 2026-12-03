mod dialogs;
mod files;
mod render;
mod render_dialogs;
mod session;
mod sidebar;
#[cfg(test)]
mod tests;
mod theme;
mod transfer;
mod widgets;

use self::widgets::make_input;
use crate::backend::{
    BackendCommand, BackendEvent, Direction, HostKeyDecision, RemoteFileInfo, SftpWorker,
};
use crate::model::{
    AuthMethod, ConnectionProfile, FileEntry, Settings, ThemePreference, new_id, sort_entries,
};
use crate::theme_anim;
use crate::util::{
    format_mode, format_mode_symbolic, format_progress, format_size, format_speed, format_time,
    join_remote, path_file_name, remote_parent,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::*;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::theme::{Theme, ThemeColor, ThemeMode};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, InteractiveElementExt as _, Sizable, StyledExt, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::{Instant, UNIX_EPOCH};

/// 自定义标题栏高度。提示通知等浮层的定位也依赖它。
const TITLE_BAR_HEIGHT: f32 = 36.0;

static APP_ICON_IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../../assets/app-icon.png").to_vec(),
    ))
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Local,
    Remote,
}

#[derive(Clone)]
struct DragItem {
    source: Side,
    path: String,
    name: String,
    is_dir: bool,
}

impl DragItem {
    fn from_entry(side: Side, entry: &FileEntry) -> Self {
        Self {
            source: side,
            path: entry.path.clone(),
            name: entry.name.clone(),
            is_dir: entry.is_dir,
        }
    }
}

/// 一次文件拖拽的载荷。
/// 包含所有选中的条目，以便通过一次拖拽传输一批文件。
///
/// `items` 是共享的，因此为同一选择渲染的每一行都可以指向同一个列表，而无需克隆每个选中的名称。
#[derive(Clone)]
struct FileDrag {
    source: Side,
    items: Arc<Vec<DragItem>>,
}

impl FileDrag {
    fn single(item: DragItem) -> Self {
        Self {
            source: item.source,
            items: Arc::new(vec![item]),
        }
    }

    /// 拖拽预览中显示的标签。
    fn label(&self) -> SharedString {
        match self.items.as_slice() {
            [item] => item.name.clone().into(),
            items => format!("{} 个项目", items.len()).into(),
        }
    }

    /// 只有当所有被拖拽的条目都是文件夹时，预览才使用文件夹图标。
    fn all_dirs(&self) -> bool {
        !self.items.is_empty() && self.items.iter().all(|item| item.is_dir)
    }
}

/// 一个文件面板的多选状态。
///
/// 选择基于当前可见（过滤后）条目的索引，因此每当列表或过滤条件变化时都会被清空。
#[derive(Clone, Default)]
struct Selection {
    indices: HashSet<usize>,
    /// 最近一次非 Shift 选择的锚点，用于 Shift+单击范围选择。
    anchor: Option<usize>,
}

impl Selection {
    fn clear(&mut self) {
        self.indices.clear();
        self.anchor = None;
    }

    fn len(&self) -> usize {
        self.indices.len()
    }

    /// 选中多个条目时为真；批量模式会禁用单文件的上下文菜单。
    fn is_multi(&self) -> bool {
        self.indices.len() > 1
    }

    fn select_only(&mut self, index: usize) {
        self.indices.clear();
        self.indices.insert(index);
        self.anchor = Some(index);
    }

    /// 处理一次行点击：普通点击替换选择，辅助键（Ctrl / Cmd）切换单个条目，Shift 从锚点选择一段范围。
    fn apply_click(&mut self, index: usize, shift: bool, toggle: bool, len: usize) {
        self.retain_valid(len);
        if shift {
            let anchor = self.anchor.unwrap_or(index);
            let (start, end) = if anchor <= index {
                (anchor, index)
            } else {
                (index, anchor)
            };
            self.indices = (start..=end).collect();
            self.anchor = Some(anchor);
        } else if toggle {
            if !self.indices.remove(&index) {
                self.indices.insert(index);
            }
            self.anchor = Some(index);
        } else {
            self.select_only(index);
        }
    }

    /// 丢弃列表中已不存在的索引。
    fn retain_valid(&mut self, len: usize) {
        self.indices.retain(|index| *index < len);
        if self.anchor.is_some_and(|anchor| anchor >= len) {
            self.anchor = self.indices.iter().min().copied();
        }
    }

    /// 按列表顺序返回选中的条目，用于构建批量拖拽。
    fn drag_items(&self, side: Side, entries: &[FileEntry]) -> Vec<DragItem> {
        let mut indices: Vec<usize> = self.indices.iter().copied().collect();
        indices.sort_unstable();
        indices
            .into_iter()
            .filter_map(|index| entries.get(index))
            .map(|entry| DragItem::from_entry(side, entry))
            .collect()
    }
}

#[derive(Clone, Debug)]
enum SidebarDragItem {
    Group { id: String, name: String },
    Connection { id: String, name: String },
}

impl SidebarDragItem {
    fn name(&self) -> &str {
        match self {
            Self::Group { name, .. } | Self::Connection { name, .. } => name,
        }
    }

    fn is_group(&self) -> bool {
        matches!(self, Self::Group { .. })
    }
}

/// 如果此时释放指针，侧边栏拖拽将插入到的位置。
#[derive(Clone, Debug, PartialEq, Eq)]
enum SidebarDropTarget {
    /// 在另一个分组表头之前或之后插入分组。
    Group { id: String, before: bool },
    /// 在另一条连接行之前或之后插入连接。
    Connection { id: String, before: bool },
    /// 将连接追加到分组的末尾。
    GroupEnd { group_id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusKind {
    Info,
    Success,
    Error,
}

#[derive(Clone)]
struct ConnectedInfo {
    profile_id: String,
    name: String,
    endpoint: String,
    username: String,
}

struct LocalPane {
    path: PathBuf,
    all_entries: Arc<Vec<FileEntry>>,
    entries: Arc<Vec<FileEntry>>,
    selection: Selection,
    error: Option<String>,
}

struct RemotePane {
    path: String,
    all_entries: Arc<Vec<FileEntry>>,
    entries: Arc<Vec<FileEntry>>,
    selection: Selection,
    loading: bool,
    error: Option<String>,
}

struct SessionState {
    info: ConnectedInfo,
    pane: RemotePane,
    scroll: UniformListScrollHandle,
    home: String,
}

struct TransferView {
    /// 此传输所属的会话（服务器）。
    /// 仅当该会话处于活动状态时，才会显示进度行。
    session_id: String,
    id: u64,
    name: String,
    direction: Direction,
    total: u64,
    transferred: u64,
    speed: f64,
    last_sample: Instant,
    last_bytes: u64,
    done: bool,
    ok: bool,
    cancelled: bool,
    cancelling: bool,
    message: String,
}

impl TransferView {
    fn new(session_id: String, id: u64, name: String, direction: Direction, total: u64) -> Self {
        Self {
            session_id,
            id,
            name,
            direction,
            total,
            transferred: 0,
            speed: 0.0,
            last_sample: Instant::now(),
            last_bytes: 0,
            done: false,
            ok: true,
            cancelled: false,
            cancelling: false,
            message: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotificationKind {
    Info,
    Success,
    Cancel,
    Warning,
    Error,
}

enum ContextTarget {
    Group {
        id: String,
        name: String,
    },
    Connection {
        id: String,
        name: String,
    },
    File {
        side: Side,
        session_id: Option<String>,
        path: String,
        name: String,
        is_dir: bool,
        permissions: Option<u32>,
    },
}

struct ContextMenuState {
    position: gpui_kit::Point<Pixels>,
    target: ContextTarget,
}

struct ConnectionForm {
    editing_id: Option<String>,
    copying: bool,
    group_id: Option<String>,
    name: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    key_path: Entity<InputState>,
    passphrase: Entity<InputState>,
    remote_dir: Entity<InputState>,
    use_key: bool,
    error: Option<SharedString>,
}

struct GroupForm {
    editing_id: Option<String>,
    name: Entity<InputState>,
    error: Option<SharedString>,
}

struct RenameForm {
    side: Side,
    session_id: Option<String>,
    path: String,
    name: Entity<InputState>,
    error: Option<SharedString>,
}

struct ChmodForm {
    session_id: String,
    path: String,
    name: String,
    /// 所有者 / 组 / 其他的权限位，掩码为 `0o777`。
    mode: u32,
}

struct FileInfoForm {
    name: String,
    path: String,
    loading: bool,
    info: Option<RemoteFileInfo>,
    error: Option<String>,
}

/// 后端发来的待处理问题：“你信任这个服务器密钥吗？”
struct HostKeyPrompt {
    profile_id: String,
    request_id: u64,
    host: String,
    port: u16,
    key_type: String,
    fingerprint: String,
    /// 当此主机先前受信任的密钥不再匹配时设置。
    previous_fingerprint: Option<String>,
}

#[derive(Clone)]
struct QueuedUpload {
    session_id: String,
    local: PathBuf,
    remote: String,
    name: String,
}

/// 本地目标已存在、等待用户确认覆盖的下载。
#[derive(Clone)]
struct QueuedDownload {
    session_id: String,
    remote: String,
    local: PathBuf,
    name: String,
}

impl QueuedDownload {
    fn into_request(self) -> TransferRequest {
        TransferRequest::Download {
            session_id: self.session_id,
            remote: self.remote,
            local: self.local,
            name: self.name,
        }
    }
}

/// 等待分发到后端的单个上传或下载。
#[derive(Clone)]
enum TransferRequest {
    Upload {
        session_id: String,
        local: PathBuf,
        remote: String,
        name: String,
    },
    Download {
        session_id: String,
        remote: String,
        local: PathBuf,
        name: String,
    },
}

impl TransferRequest {
    fn session_id(&self) -> &str {
        match self {
            Self::Upload { session_id, .. } | Self::Download { session_id, .. } => session_id,
        }
    }

    fn direction(&self) -> Direction {
        match self {
            Self::Upload { .. } => Direction::Upload,
            Self::Download { .. } => Direction::Download,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Upload { name, .. } | Self::Download { name, .. } => name,
        }
    }
}

/// 已排到活动传输之后的传输任务。
#[derive(Clone)]
struct QueuedTransfer {
    /// 应用内标识符，用于移除特定的排队任务。
    queue_id: u64,
    request: TransferRequest,
}

#[derive(Clone)]
enum ConfirmAction {
    DeleteConnection(String),
    DeleteGroup(String),
    DeleteLocalFile {
        path: String,
        name: String,
        is_dir: bool,
    },
    DeleteRemoteFile {
        session_id: String,
        path: String,
        name: String,
    },
    UploadOverwrite(QueuedUpload),
    DownloadOverwrite(QueuedDownload),
}

struct ConfirmDialog {
    title: SharedString,
    message: SharedString,
    action: ConfirmAction,
    /// 确认按钮的标签，例如 `删除` 或 `覆盖`。
    confirm_label: SharedString,
    /// 确认按钮的图标。
    confirm_icon: IconName,
    /// 确认按钮是否使用危险样式。
    danger: bool,
}

enum DialogState {
    None,
    Connection(ConnectionForm),
    Group(GroupForm),
    Rename(RenameForm),
    Chmod(ChmodForm),
    FileInfo(FileInfoForm),
    HostKey(HostKeyPrompt),
    Confirm(ConfirmDialog),
}

impl Default for DialogState {
    fn default() -> Self {
        Self::None
    }
}

pub struct RgFtpApp {
    settings: Settings,
    worker: SftpWorker,
    _event_task: Task<()>,
    local: LocalPane,
    local_scroll: UniformListScrollHandle,
    sessions: HashMap<String, SessionState>,
    active_session: Option<String>,
    connecting: HashSet<String>,
    /// 用户主动要求断开的会话，这样匹配的 `Disconnected`事件就不会被误认为是服务器端故障。
    disconnecting: HashSet<String>,
    /// 意外断开连接，按配置 id 索引，显示在侧边栏行上。
    disconnected_notices: HashMap<String, SharedString>,
    dialog: DialogState,
    transfer: Option<TransferView>,
    transfer_queue: VecDeque<QueuedTransfer>,
    transfer_queue_scroll: UniformListScrollHandle,
    next_queue_id: u64,
    status: SharedString,
    status_kind: StatusKind,
    collapsed_groups: HashSet<String>,
    context_menu: Option<ContextMenuState>,
    show_hidden_files: bool,
    local_search: Entity<InputState>,
    remote_search: Entity<InputState>,
    remote_path: Entity<InputState>,
    local_query: String,
    remote_query: String,
    /// 一次用户发起的远程导航正在等待后端列表结果，因此即使路径框拥有焦点，结果也必须更新它。
    pending_path_jump: bool,
    _search_subscriptions: Vec<Subscription>,
    /// 跟随系统主题时监听操作系统的深色 / 浅色切换。
    _appearance_subscription: Option<Subscription>,
    pending_notifications: Vec<Notification>,
    pending_upload_overwrite: std::collections::VecDeque<QueuedUpload>,
    pending_download_overwrite: std::collections::VecDeque<QueuedDownload>,
    sidebar_drop_target: Option<SidebarDropTarget>,
    /// 文件拖拽正在没有连接会话时悬停在远程面板上。
    remote_drag_blocked: bool,
    /// 覆盖手动明暗切换的淡入淡出 + 圆形光晕。
    theme_transition: Option<ThemeTransition>,
}

/// 正在进行中的手动主题切换，从点击点开始逐帧驱动。
struct ThemeTransition {
    /// 主题按钮的窗口内坐标（像素）。
    origin_x: f32,
    origin_y: f32,
    /// 从原点到最远窗口角的距离，并留有余量。
    radius: f32,
    from: ThemeColor,
    to: ThemeColor,
    target: ThemeMode,
    started: Instant,
}

impl RgFtpApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = Settings::load();

        crate::taskbar::init(window);

        match settings.theme {
            Some(ThemePreference::Light) => {
                Theme::change(ThemeMode::Light, Some(window), cx);
            }
            Some(ThemePreference::Dark) => {
                Theme::change(ThemeMode::Dark, Some(window), cx);
            }
            None => Theme::sync_system_appearance(Some(window), cx),
        }

        let local_path = settings
            .local_dir
            .clone()
            .filter(|path| path.is_dir())
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));

        let collapsed_groups: HashSet<String> = settings
            .groups
            .iter()
            .map(|group| group.id.clone())
            .collect();

        let (event_tx, event_rx) = async_channel::unbounded();
        let worker = SftpWorker::spawn(event_tx);

        let local_search = make_input(window, cx, "模糊搜索本地文件", "", false);
        let remote_search = make_input(window, cx, "模糊搜索远程文件", "", false);
        let remote_path = make_input(window, cx, "粘贴远程路径后按回车跳转", "", false);

        let mut app = Self {
            settings,
            worker,
            _event_task: Task::ready(()),
            local: LocalPane {
                path: local_path.clone(),
                all_entries: Arc::new(Vec::new()),
                entries: Arc::new(Vec::new()),
                selection: Selection::default(),
                error: None,
            },
            local_scroll: UniformListScrollHandle::new(),
            sessions: HashMap::new(),
            active_session: None,
            connecting: HashSet::new(),
            disconnecting: HashSet::new(),
            disconnected_notices: HashMap::new(),
            dialog: DialogState::None,
            transfer: None,
            transfer_queue: VecDeque::new(),
            transfer_queue_scroll: UniformListScrollHandle::new(),
            next_queue_id: 1,
            status: "从左侧选择一个连接开始".into(),
            status_kind: StatusKind::Info,
            collapsed_groups,
            context_menu: None,
            show_hidden_files: false,
            local_search: local_search.clone(),
            remote_search: remote_search.clone(),
            remote_path: remote_path.clone(),
            local_query: String::new(),
            remote_query: String::new(),
            pending_path_jump: false,
            _search_subscriptions: Vec::new(),
            _appearance_subscription: None,
            pending_notifications: Vec::new(),
            pending_upload_overwrite: std::collections::VecDeque::new(),
            pending_download_overwrite: std::collections::VecDeque::new(),
            sidebar_drop_target: None,
            remote_drag_blocked: false,
            theme_transition: None,
        };

        app._search_subscriptions = vec![
            cx.subscribe_in(
                &local_search,
                window,
                |this: &mut Self, state, event: &gpui_kit::component::input::InputEvent, _, cx| {
                    if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                        let query = state.read(cx).value().to_string();
                        this.set_local_query(query, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &remote_search,
                window,
                |this: &mut Self, state, event: &gpui_kit::component::input::InputEvent, _, cx| {
                    if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                        let query = state.read(cx).value().to_string();
                        this.set_remote_query(query, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &remote_path,
                window,
                |this: &mut Self, state, event: &gpui_kit::component::input::InputEvent, _, cx| {
                    if matches!(
                        event,
                        gpui_kit::component::input::InputEvent::PressEnter { .. }
                    ) {
                        let path = state.read(cx).value().to_string();
                        this.navigate_remote_path(path, cx);
                    }
                },
            ),
        ];

        app.load_local_dir(local_path, cx);

        app._appearance_subscription =
            Some(cx.observe_window_appearance(window, |this, window, cx| {
                this.sync_system_theme(window, cx);
            }));

        // 只要有上传或下载正在进行，就保持窗口打开，以免用户关闭窗口时意外终止传输。
        let weak_app = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let Ok(allowed) = weak_app.update(cx, |app, cx| {
                if app.has_transfer_tasks() {
                    app.push_notification(
                        NotificationKind::Error,
                        "传输进行中，暂时无法关闭窗口",
                        cx,
                    );
                    false
                } else {
                    true
                }
            }) else {
                return true;
            };
            allowed
        });

        app._event_task = cx.spawn(async move |this, cx| {
            while let Ok(event) = event_rx.recv().await {
                if this
                    .update_in(cx, |app, window, cx| {
                        app.handle_backend_event(event, window, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        app
    }
}

impl Render for RgFtpApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.pending_notifications.is_empty() {
            let pending = std::mem::take(&mut self.pending_notifications);
            for notification in pending {
                window.push_notification(notification, cx);
            }
        }

        let colors = cx.theme().colors;
        let context_menu = self.render_context_menu(window, cx);
        let dialog = self.render_dialog(cx);
        let theme_reveal = self.render_theme_reveal();

        div()
            .size_full()
            .relative()
            .bg(self.app_background(cx))
            .text_color(colors.foreground)
            .child(
                v_flex()
                    .size_full()
                    .child(self.render_header(window, cx))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h_0()
                            .child(self.render_sidebar(cx))
                            .child(self.render_main(cx)),
                    ),
            )
            .on_drag_move(cx.listener(|this, _: &DragMoveEvent<FileDrag>, _, cx| {
                this.set_sidebar_drop_target(None, cx);
            }))
            .on_drop(cx.listener(|this, _: &SidebarDragItem, _, cx| {
                this.set_sidebar_drop_target(None, cx);
            }))
            .when_some(context_menu, |this, menu| this.child(menu))
            .when_some(dialog, |this, dialog| this.child(dialog))
            .when_some(theme_reveal, |this, reveal| this.child(reveal))
    }
}
