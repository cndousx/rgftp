// 发布构建启动时不显示控制台窗口。
// 调试构建保留控制台，以便查看日志和 panic 信息。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod backend;
mod model;
mod taskbar;
mod theme_anim;
mod util;

use app::RgFtpApp;
use gpui_kit::component::TitleBar;
use gpui_kit::*;

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            gpui_kit::init(cx);

            let mut options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(px(1280.0), px(820.0)),
                    cx,
                )),
                window_min_size: Some(size(px(1280.0), px(820.0))),
                ..TitleBar::window_options()
            };
            if let Some(titlebar) = &mut options.titlebar {
                titlebar.title = Some("RGFTP - SFTP 客户端".into());
            }

            gpui_kit::open_window(options, cx, |window, cx| {
                let app = cx.new(|cx| RgFtpApp::new(window, cx));
                cx.new(|cx| gpui_kit::component::Root::new(app, window, cx))
            })
            .expect("failed to open RGFTP window");
        });
}
