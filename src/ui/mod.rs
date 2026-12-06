//! UI styling, Cairo custom widgets, pages, and application window for Neo A2A Desktop.

pub mod agent_cards;
pub mod agent_task_dialogs;
pub mod command_palette;
pub mod composer;
pub mod crud_info_dialogs;
pub mod game_dialogs;
pub mod login_dialog;
pub mod monitor_page;
pub mod office_page;
pub mod office_renderer;
pub mod office_sim;
pub mod pages_primary;
pub mod pages_secondary;
pub mod pixel_sprites;
pub mod project_invite_dialogs;
pub mod prompt_viewer;
pub mod shared_data_page;
pub mod task_composer;
pub mod toast;
pub mod topbar;
pub mod widgets;
pub mod window;

use crate::models::APP_ID;
use crate::runtime::AppRuntime;
use gtk4::prelude::*;

const STYLE_CSS: &str = include_str!("style.css");

pub fn load_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(STYLE_CSS);
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

pub fn run_app(runtime: AppRuntime) -> i32 {
    let app = libadwaita::Application::builder()
        .application_id(APP_ID)
        .build();

    let rt_activate = runtime.clone();
    app.connect_activate(move |app| {
        libadwaita::StyleManager::default()
            .set_color_scheme(libadwaita::ColorScheme::ForceDark);
        load_css();
        rt_activate.spawn_environment_discovery();
        let win = window::build_main_window(app, rt_activate.clone());
        win.present();
    });

    let rt_shutdown = runtime;
    app.connect_shutdown(move |_| {
        rt_shutdown.shutdown();
    });

    // CLI flags (--project, --data-dir, --version) are handled in main.rs before GApplication
    // starts, so pass an empty arg slice to prevent GApplication from rejecting custom flags.
    let empty: [&str; 0] = [];
    app.run_with_args(&empty).into()
}
