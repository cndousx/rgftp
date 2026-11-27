use super::*;

impl RgFtpApp {
    /// Switches to the opposite theme, with the new palette expanding out of
    /// the point that was clicked.
    pub(super) fn toggle_theme(
        &mut self,
        origin_x: f32,
        origin_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Ignore repeat clicks while a switch is playing: the palette sits
        // halfway between the two themes and has no stable direction yet.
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

    /// Advances the palette fade by one frame and keeps the animation running
    /// until the target theme is reached.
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
            // Reload the registered theme so tokens that carry gradients and
            // the exact palette replace the interpolated colors.
            Theme::change(target, None, cx);
            cx.notify();
        } else {
            cx.notify();
            cx.on_next_frame(window, |this, window, cx| {
                this.advance_theme_transition(window, cx);
            });
        }
    }

    /// The circular wash painted over the page while the palette fades.
    pub(super) fn render_theme_reveal(&self) -> Option<AnyElement> {
        let transition = self.theme_transition.as_ref()?;
        let progress = theme_anim::progress(transition.started);
        let radius = transition.radius * theme_anim::ease(progress);
        // Fade out while growing, so nothing pops when the circle reaches the
        // last corner and the transition ends.
        let alpha = 0.5 * (1.0 - progress);
        // Tinted with the palette being entered, so the wave is legible in both
        // directions instead of blending into the background it sits on.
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

    /// Blend of the two modes, 0 for light and 1 for dark. Follows a running
    /// switch, for the few colors that are not theme tokens.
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
