//! Shunt 原生桌面端（GPUI + gpui-component）主入口

// 在 Windows 发布模式下隐藏控制台黑框窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod components;
mod icons;
mod persistence;
mod state;
mod theme;
mod utils;
mod views;

use gpui::{
    App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use gpui_component::Root;

use crate::app::ShuntApp;
use crate::state::GitAppState;

fn main() {
    let app = gpui_platform::application().with_assets(icons::app_assets());

    app.run(move |cx: &mut App| {
        gpui_component::init(cx);
        theme::configure_fonts(cx);
        app::bind_global_keys(cx);

        let app_state = cx.new(GitAppState::new);
        let initial_theme = app_state.read(cx).theme;
        theme::apply_theme(initial_theme, cx);

        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(960.0), px(640.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("Shunt".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        cx.spawn(async move |cx| {
            cx.open_window(options, move |window, cx| {
                let view = cx.new(|cx| ShuntApp::new(app_state.clone(), window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            })
            .await
            .expect("创建 Shunt 主窗口失败");
        })
        .detach();
    });
}
