use super::*;

/// 顶部标题栏背景色（浅色主题）0xf8f8f8
pub(super) const TITLE_BAR_BG_LIGHT: u32 = 0xf5f6f8;
/// App 主体背景色（浅色主题）0xffffff
pub(super) const APP_BG_LIGHT: u32 = 0xffffff;

/// 顶部标题栏背景色（深色主题）0x191a1b
pub(super) const TITLE_BAR_BG_DARK: u32 = 0x191a1b;
/// App 主体背景色（深色主题）0x1b1c1f
pub(super) const APP_BG_DARK: u32 = 0x121314;

/// 窗口关闭按钮的悬停背景色。
pub(super) const WINDOW_CLOSE_HOVER_BG: u32 = 0xd7302e;

/// 主题按钮的三个状态，点击后按 浅色 → 深色 → 跟随系统 循环。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ThemeChoice {
    Light,
    Dark,
    System,
}

impl ThemeChoice {
    /// 已经保存的偏好对应的按钮状态；没有手动选择时就是在跟随系统。
    pub(super) fn from_preference(preference: Option<ThemePreference>) -> Self {
        match preference {
            Some(ThemePreference::Light) => Self::Light,
            Some(ThemePreference::Dark) => Self::Dark,
            None => Self::System,
        }
    }

    /// 下一次点击进入的状态。
    ///
    /// 离开“跟随系统”时总是切到与当前外观相反的一侧，这样每次点击都能立刻看到变化。
    pub(super) fn next(self, dark_now: bool) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
            Self::System if dark_now => Self::Light,
            Self::System => Self::Dark,
        }
    }

    /// 按钮图标表示当前所处的状态，跟随系统使用 `SunMoon`。
    pub(super) fn icon(self) -> IconName {
        match self {
            Self::Light => IconName::Sun,
            Self::Dark => IconName::Moon,
            Self::System => IconName::SunMoon,
        }
    }

    /// 状态的名字，用于 toast 和按钮提示。
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Light => "浅色",
            Self::Dark => "深色",
            Self::System => "跟随系统",
        }
    }

    /// 下一次点击会切换到的目标，用于按钮提示。
    pub(super) fn hint(self, _dark_now: bool) -> &'static str {
        // match self.next(dark_now) {
        //     Self::Light => "切换到浅色主题",
        //     Self::Dark => "切换到深色主题",
        //     Self::System => "切换到跟随系统主题",
        // }
        match self {
            Self::Light => "主题：浅色",
            Self::Dark => "主题：深色",
            _ => "主题：跟随系统",
        }
    }

    /// 要写入设置的偏好；跟随系统时清空手动选择。
    pub(super) fn preference(self) -> Option<ThemePreference> {
        match self {
            Self::Light => Some(ThemePreference::Light),
            Self::Dark => Some(ThemePreference::Dark),
            Self::System => None,
        }
    }

    /// 该状态实际要显示的模式；跟随系统时取窗口当前的外观。
    pub(super) fn mode(self, window: &Window) -> ThemeMode {
        match self {
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
            Self::System => ThemeMode::from(window.appearance()),
        }
    }
}

impl RgFtpApp {
    /// 按 浅色 → 深色 → 跟随系统 循环，新调色板从被点击的位置向外扩展。
    pub(super) fn cycle_theme(
        &mut self,
        origin_x: f32,
        origin_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 切换正在进行时忽略重复点击：此时调色板处于两个主题之间，还没有稳定的方向。
        if self.theme_transition.is_some() {
            return;
        }

        let current = ThemeChoice::from_preference(self.settings.theme);
        let next = current.next(cx.theme().mode.is_dark());
        let target = next.mode(window);

        self.settings.theme = next.preference();
        self.settings.save();

        // 三个状态里有两个可能看起来一样，因此在右上角说明现在处于哪个主题。
        self.push_toast(
            ToastKind::Success,
            format!("主题：已切换到{}主题", next.label()),
            cx,
        );

        if cx.reduce_motion() {
            Theme::change(target, Some(window), cx);
            cx.notify();
            return;
        }

        let from = cx.theme().colors;
        let to = theme_anim::palette_for(target, cx);
        let viewport = window.viewport_size();
        let dx = origin_x.max(f32::from(viewport.width) - origin_x);
        let dy = origin_y.max(f32::from(viewport.height) - origin_y);
        let radius = (dx * dx + dy * dy).sqrt() + 48.0;

        self.theme_transition = Some(ThemeTransition {
            origin_x,
            origin_y,
            radius,
            from,
            to,
            target,
            started: Instant::now(),
        });
        self.advance_theme_transition(window, cx);
    }

    /// 跟随系统主题时，操作系统切换深色 / 浅色后立即同步。
    ///
    /// 手动选择了浅色或深色时保持不动，直到用户再次点击主题按钮。
    pub(super) fn sync_system_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 正在淡入到某个主题时先不打断，等这一次切换结束。
        if self.settings.theme.is_some() || self.theme_transition.is_some() {
            return;
        }

        Theme::sync_system_appearance(Some(window), cx);
        cx.notify();
    }

    /// 将调色板淡入推进一帧，并持续运行动画，直到到达目标主题。
    pub(super) fn advance_theme_transition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((started, from, to, target)) = self.theme_transition.as_ref().map(|transition| {
            (
                transition.started,
                transition.from,
                transition.to,
                transition.target,
            )
        }) else {
            return;
        };

        let t = theme_anim::progress(started);
        theme_anim::apply(theme_anim::blend(from, to, theme_anim::ease(t)), cx);

        if t >= 1.0 {
            self.theme_transition = None;
            // 重新加载已注册的主题，以便带渐变的 token 和精确的调色板替换插值后的颜色。
            Theme::change(target, None, cx);
            cx.notify();
        } else {
            cx.notify();
            cx.on_next_frame(window, |this, window, cx| {
                this.advance_theme_transition(window, cx);
            });
        }
    }

    /// 调色板淡入期间绘制在页面上的圆形光晕。
    pub(super) fn render_theme_reveal(&self) -> Option<AnyElement> {
        let transition = self.theme_transition.as_ref()?;
        let progress = theme_anim::progress(transition.started);
        let radius = transition.radius * theme_anim::ease(progress);
        // 在扩大时淡出，这样当圆形到达最后一个角、过渡结束时不会突然跳变。
        let alpha = 0.5 * (1.0 - progress);
        // 使用正在进入的 App 背景色上色，使波纹在两个方向上都清晰可辨，而不会融入其下方的背景。
        let wash = Self::app_background_for(transition.target).opacity(alpha);

        Some(
            div()
                .absolute()
                .left(px(transition.origin_x - radius))
                .top(px(transition.origin_y - radius))
                .w(px(radius * 2.0))
                .h(px(radius * 2.0))
                .rounded_full()
                .bg(wash)
                .into_any_element(),
        )
    }

    /// App 主体背景色，按当前明暗程度在浅色 / 深色之间插值。
    pub(super) fn app_background(&self, cx: &App) -> Hsla {
        theme_anim::mix_color(
            rgb(APP_BG_LIGHT).into(),
            rgb(APP_BG_DARK).into(),
            self.theme_darkness(cx),
        )
    }

    /// 某个主题模式对应的 App 主体背景色。
    /// 用于主题切换光晕这类只关心目标颜色、不需要插值的地方。
    pub(super) fn app_background_for(mode: ThemeMode) -> Hsla {
        rgb(if mode.is_dark() {
            APP_BG_DARK
        } else {
            APP_BG_LIGHT
        })
        .into()
    }

    /// 顶部标题栏背景色，按当前明暗程度在浅色 / 深色之间插值。
    /// 底部传输状态条也复用这套颜色，保持窗口上下两条 chrome 一致。
    pub(super) fn title_bar_background(&self, cx: &App) -> Hsla {
        theme_anim::mix_color(
            rgb(TITLE_BAR_BG_LIGHT).into(),
            rgb(TITLE_BAR_BG_DARK).into(),
            self.theme_darkness(cx),
        )
    }

    /// 两种模式的混合程度，0 表示浅色，1 表示深色。
    /// 会跟随正在进行的切换，用于少数不是主题 token 的颜色。
    pub(super) fn theme_darkness(&self, cx: &App) -> f32 {
        let current = if cx.theme().mode.is_dark() { 1.0 } else { 0.0 };
        match self.theme_transition.as_ref() {
            Some(transition) => {
                let target = if transition.target.is_dark() {
                    1.0
                } else {
                    0.0
                };
                let eased = theme_anim::ease(theme_anim::progress(transition.started));
                current + (target - current) * eased
            }
            None => current,
        }
    }
}
