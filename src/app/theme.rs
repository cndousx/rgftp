use super::*;

impl RgFtpApp {
    /// 切换到相反的主题，新调色板从被点击的位置向外扩展。
    pub(super) fn toggle_theme(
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

        let target = if cx.theme().mode.is_dark() {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        self.settings.theme = Some(if target.is_dark() {
            ThemePreference::Dark
        } else {
            ThemePreference::Light
        });
        self.settings.save();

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
        // 使用正在进入的调色板上色，使波纹在两个方向上都清晰可辨，而不会融入其下方的背景。
        let wash = transition.to.background.opacity(alpha);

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
