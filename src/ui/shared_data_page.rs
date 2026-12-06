//! Shared Data page and compact dashboard strip. File discovery is bounded and
//! sensitive filenames are never listed. Summaries and full content are redacted.

use crate::models::now_ts;
use crate::runtime::AppRuntime;
use crate::shared_data::{
    SharedDataSnapshot, SharedFile, format_bytes, open_shared_root, read_shared_file_detail,
    scan_shared_data,
};
use crate::ui::widgets::{clear_box, make_icon_btn, make_pill, make_toggle_icon_btn, set_icon_btn};
use gtk4::prelude::*;
use libadwaita::prelude::AdwWindowExt;
use std::rc::Rc;

fn active_project(runtime: &AppRuntime) -> String {
    runtime.db.get_setting_or("project_path", ".")
}

fn animations_enabled() -> bool {
    gtk4::Settings::default()
        .map(|s| s.is_gtk_enable_animations())
        .unwrap_or(true)
}

fn enabled_agents(runtime: &AppRuntime) -> usize {
    runtime
        .db
        .list_agent_profiles()
        .iter()
        .filter(|a| a.enabled)
        .count()
}

fn snapshot_for(runtime: &AppRuntime) -> SharedDataSnapshot {
    scan_shared_data(
        &runtime.data_dir,
        &active_project(runtime),
        enabled_agents(runtime),
    )
}

fn status_class(snapshot: &SharedDataSnapshot) -> &'static str {
    match snapshot.status_label() {
        "READY" => "pill-verified",
        "EMPTY" => "pill-idle",
        "NOT INITIALIZED" => "pill-stopped",
        _ => "pill-error",
    }
}

fn open_root(parent: &impl IsA<gtk4::Window>, runtime: &AppRuntime, on_toast: &Rc<dyn Fn(&str)>) {
    let project = active_project(runtime);
    match open_shared_root(&runtime.data_dir, &project) {
        Ok(path) => on_toast(&format!("Opened shared data folder: {}", path.display())),
        Err(e) => on_toast(&e),
    }
    let _ = parent;
}

pub fn open_shared_files_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: &AppRuntime,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let snapshot = snapshot_for(runtime);
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(820)
        .default_height(640)
        .title("Shared Data — Files")
        .build();
    win.add_css_class("neo-window");
    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.set_margin_top(14);
    body.set_margin_bottom(14);
    body.set_margin_start(16);
    body.set_margin_end(16);
    let summary = gtk4::Label::builder()
        .label(snapshot.summary_line())
        .xalign(0.0)
        .wrap(true)
        .build();
    summary.add_css_class("neo-muted");
    body.append(&summary);

    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    if snapshot.files.is_empty() {
        let empty = gtk4::Label::builder()
            .label(if snapshot.exists {
                "No safe files in the shared data vault yet."
            } else {
                "Shared data vault is not initialized for this project."
            })
            .xalign(0.0)
            .build();
        empty.add_css_class("neo-muted");
        list.append(&empty);
    } else {
        for file in snapshot.files {
            list.append(&build_file_row(
                snapshot.root.clone(),
                file,
                on_toast.clone(),
            ));
        }
    }
    let scroll = gtk4::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    scroll.set_child(Some(&list));
    body.append(&scroll);
    toolbar.set_content(Some(&body));
    win.set_content(Some(&toolbar));
    win.present();
}

fn build_file_row(
    root: std::path::PathBuf,
    file: SharedFile,
    on_toast: Rc<dyn Fn(&str)>,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    row.add_css_class("neo-shared-file");
    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let icon_name = if file.relative_path.ends_with(".md")
        || file.relative_path.ends_with(".txt")
        || file.relative_path.ends_with(".log")
    {
        "folder-documents-symbolic"
    } else {
        "text-x-generic-symbolic"
    };
    let file_icon = gtk4::Image::from_icon_name(icon_name);
    file_icon.set_pixel_size(15);
    file_icon.add_css_class("neo-muted");
    let name = gtk4::Label::builder()
        .label(&file.relative_path)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk4::pango::EllipsizeMode::Middle)
        .build();
    name.add_css_class("neo-section-title");
    let meta = gtk4::Label::new(Some(&format!(
        "{}  •  {}",
        format_bytes(file.size_bytes),
        file.status
    )));
    meta.add_css_class("neo-mono");
    let show_btn = make_toggle_icon_btn(
        "pan-down-symbolic",
        Some("Show Details"),
        "Expand a redacted preview of this file in place",
        true,
    );
    let open_btn = make_icon_btn(
        "view-fullscreen-symbolic",
        Some("Full View"),
        "Open the redacted file in a dedicated viewer",
        true,
    );
    let root_c = root.clone();
    let file_c = file.clone();
    let toast_c = on_toast.clone();
    open_btn.connect_clicked(move |btn| {
        if let Some(win) = btn.root().and_then(|r| r.downcast::<gtk4::Window>().ok()) {
            open_file_detail_dialog(&win, root_c.clone(), file_c.clone(), toast_c.clone());
        }
    });
    top.append(&file_icon);
    top.append(&name);
    top.append(&meta);
    top.append(&show_btn);
    top.append(&open_btn);
    row.append(&top);

    let summary = gtk4::Label::builder()
        .label(&file.summary)
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(96)
        .build();
    summary.add_css_class("neo-muted");
    row.append(&summary);

    let revealer = gtk4::Revealer::builder()
        .reveal_child(false)
        .transition_type(gtk4::RevealerTransitionType::SlideDown)
        .transition_duration(if animations_enabled() { 150 } else { 0 })
        .build();
    let tv = gtk4::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .wrap_mode(gtk4::WrapMode::WordChar)
        .build();
    tv.add_css_class("neo-terminal");
    tv.buffer().set_text("Loading redacted content...");
    let sc = gtk4::ScrolledWindow::builder()
        .min_content_height(100)
        .max_content_height(220)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    sc.set_child(Some(&tv));
    revealer.set_child(Some(&sc));
    row.append(&revealer);

    let loaded = std::rc::Rc::new(std::cell::Cell::new(false));
    let root_d = root.clone();
    let file_d = file.clone();
    show_btn.connect_toggled(move |btn| {
        let show = btn.is_active();
        if show && !loaded.get() {
            match read_shared_file_detail(&root_d, &file_d.relative_path) {
                Ok(content) => tv.buffer().set_text(&content),
                Err(e) => tv.buffer().set_text(&format!("Content unavailable: {e}")),
            }
            loaded.set(true);
        }
        revealer.set_reveal_child(show);
        set_icon_btn(
            btn.upcast_ref(),
            if show { "pan-up-symbolic" } else { "pan-down-symbolic" },
            Some(if show { "Hide Details" } else { "Show Details" }),
            "Toggle redacted file preview",
        );
    });
    row
}

fn open_file_detail_dialog(
    parent: &impl IsA<gtk4::Window>,
    root: std::path::PathBuf,
    file: SharedFile,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(780)
        .default_height(620)
        .title(format!("Shared Data — {}", file.name))
        .build();
    win.add_css_class("neo-window");
    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.set_margin_top(14);
    body.set_margin_bottom(14);
    body.set_margin_start(16);
    body.set_margin_end(16);
    let meta = gtk4::Label::builder()
        .label(format!(
            "{}  •  {}  •  {}  •  modified {}",
            file.relative_path,
            format_bytes(file.size_bytes),
            file.kind,
            chrono::DateTime::from_timestamp(file.modified_at as i64, 0)
                .map(|d| d
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string())
                .unwrap_or_else(|| "unknown".into())
        ))
        .xalign(0.0)
        .wrap(true)
        .build();
    meta.add_css_class("neo-muted");
    body.append(&meta);
    match read_shared_file_detail(&root, &file.relative_path) {
        Ok(content) => {
            let tv = gtk4::TextView::builder()
                .editable(false)
                .wrap_mode(gtk4::WrapMode::WordChar)
                .build();
            tv.add_css_class("neo-terminal");
            tv.buffer().set_text(&content);
            let sc = gtk4::ScrolledWindow::builder()
                .hexpand(true)
                .vexpand(true)
                .build();
            sc.set_child(Some(&tv));
            body.append(&sc);
        }
        Err(e) => {
            let err = gtk4::Label::builder()
                .label(format!("Content unavailable: {e}"))
                .xalign(0.0)
                .wrap(true)
                .build();
            err.add_css_class("neo-banner-warn");
            body.append(&err);
        }
    }
    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    actions.set_halign(gtk4::Align::End);
    let copy_btn = make_icon_btn(
        "edit-copy-symbolic",
        Some("Copy"),
        "Copy redacted shared data content",
        false,
    );
    let root_c = root.clone();
    let file_c = file.clone();
    let toast_c = on_toast.clone();
    copy_btn.connect_clicked(move |btn| {
        match read_shared_file_detail(&root_c, &file_c.relative_path) {
            Ok(content) => {
                if let Some(display) = gtk4::gdk::Display::default() {
                    display.clipboard().set_text(&content);
                    toast_c("Copied redacted shared data content.");
                }
            }
            Err(e) => toast_c(&e),
        }
        let _ = btn;
    });
    let close = make_icon_btn(
        "window-close-symbolic",
        Some("Close"),
        "Close shared file viewer",
        false,
    );
    close.add_css_class("suggested-action");
    let win_c = win.clone();
    close.connect_clicked(move |_| win_c.close());
    actions.append(&copy_btn);
    actions.append(&close);
    body.append(&actions);
    toolbar.set_content(Some(&body));
    win.set_content(Some(&toolbar));
    win.present();
}

#[derive(Clone)]
pub struct SharedDataPage {
    pub root: gtk4::ScrolledWindow,
    runtime: AppRuntime,
    status_pill: gtk4::Label,
    summary_lbl: gtk4::Label,
    root_lbl: gtk4::Label,
    linked_box: gtk4::Box,
    files_box: gtk4::Box,
    on_toast: Rc<dyn Fn(&str)>,
}

impl SharedDataPage {
    pub fn new(runtime: AppRuntime, on_toast: Rc<dyn Fn(&str)>) -> Self {
        let root = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        body.set_margin_top(16);
        body.set_margin_bottom(18);
        body.set_margin_start(18);
        body.set_margin_end(18);
        root.set_child(Some(&body));

        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let title = gtk4::Label::builder()
            .label("Shared Data")
            .xalign(0.0)
            .hexpand(true)
            .build();
        title.add_css_class("neo-page-header");
        let open_btn = make_icon_btn(
            "folder-open-symbolic",
            Some("Open Shared Data"),
            "Create and open this project's shared data folder",
            false,
        );
        let view_btn = make_icon_btn(
            "view-list-symbolic",
            Some("View Files"),
            "View all safe shared files and redacted content",
            false,
        );
        let refresh_btn = make_icon_btn(
            "view-refresh-symbolic",
            Some("Refresh"),
            "Rescan the shared data vault",
            false,
        );
        header.append(&title);
        header.append(&open_btn);
        header.append(&view_btn);
        header.append(&refresh_btn);
        body.append(&header);

        let banner = gtk4::Label::builder()
            .label("Project-scoped shared vault. Secrets excluded; previews redacted.")
            .wrap(true)
            .xalign(0.0)
            .build();
        banner.add_css_class("neo-banner-info");
        body.append(&banner);

        let stats = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let status_pill = make_pill("SCANNING", "pill-idle");
        let summary_lbl = gtk4::Label::builder()
            .label("Scanning shared data...")
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .build();
        summary_lbl.add_css_class("neo-muted");
        stats.append(&status_pill);
        stats.append(&summary_lbl);
        body.append(&stats);

        let root_lbl = gtk4::Label::builder()
            .label("")
            .xalign(0.0)
            .selectable(true)
            .ellipsize(gtk4::pango::EllipsizeMode::Middle)
            .build();
        root_lbl.add_css_class("neo-mono");
        body.append(&root_lbl);

        let link_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        link_card.add_css_class("neo-card-subtle");
        let link_hdr = gtk4::Label::builder()
            .label("Shared Data Bus — linked agents")
            .xalign(0.0)
            .build();
        link_hdr.add_css_class("neo-section-title");
        let link_desc = gtk4::Label::builder()
            .label("Manager and enabled agents read the same project-scoped vault. This is a data link, not an authentication session.")
            .xalign(0.0)
            .wrap(true)
            .build();
        link_desc.add_css_class("neo-muted");
        let linked_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        linked_box.add_css_class("neo-shared-links");
        link_card.append(&link_hdr);
        link_card.append(&link_desc);
        link_card.append(&linked_box);
        body.append(&link_card);

        let files_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        files_card.add_css_class("neo-card");
        let files_hdr = gtk4::Label::builder().label("Files").xalign(0.0).build();
        files_hdr.add_css_class("neo-section-title");
        let files_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        files_card.append(&files_hdr);
        files_card.append(&files_box);
        body.append(&files_card);

        let page = Self {
            root,
            runtime: runtime.clone(),
            status_pill,
            summary_lbl,
            root_lbl,
            linked_box,
            files_box,
            on_toast: on_toast.clone(),
        };

        {
            let p = page.clone();
            open_btn.connect_clicked(move |btn| {
                if let Some(win) = btn.root().and_then(|r| r.downcast::<gtk4::Window>().ok()) {
                    open_root(&win, &p.runtime, &p.on_toast);
                    p.refresh();
                }
            });
        }
        {
            let p = page.clone();
            view_btn.connect_clicked(move |btn| {
                if let Some(win) = btn.root().and_then(|r| r.downcast::<gtk4::Window>().ok()) {
                    open_shared_files_dialog(&win, &p.runtime, p.on_toast.clone());
                }
            });
        }
        {
            let p = page.clone();
            refresh_btn.connect_clicked(move |_| p.refresh());
        }
        page.refresh();
        page
    }

    pub fn refresh(&self) {
        let snapshot = snapshot_for(&self.runtime);
        self.status_pill.set_text(snapshot.status_label());
        for cls in ["pill-verified", "pill-idle", "pill-stopped", "pill-error"] {
            self.status_pill.remove_css_class(cls);
        }
        self.status_pill.add_css_class(status_class(&snapshot));
        self.summary_lbl.set_text(&snapshot.summary_line());
        self.root_lbl
            .set_text(&format!("Vault: {}", snapshot.root.display()));

        clear_box(&self.linked_box);
        let manager = make_pill("Manager", "pill-shared");
        self.linked_box.append(&manager);
        let agents = self.runtime.db.list_agent_profiles();
        for agent in agents.iter().filter(|a| a.enabled) {
            let chip = make_pill(
                &format!("#{} {}", agent.position, agent.display_name),
                "pill-idle",
            );
            chip.set_tooltip_text(Some(&format!(
                "Linked to shared data • role {}",
                agent.role.short_name()
            )));
            self.linked_box.append(&chip);
        }
        if agents.iter().all(|a| !a.enabled) {
            let empty = gtk4::Label::new(Some("No enabled agents linked."));
            empty.add_css_class("neo-muted");
            self.linked_box.append(&empty);
        }

        clear_box(&self.files_box);
        if !snapshot.exists {
            let empty = gtk4::Label::builder()
                .label(
                    "No shared data vault for this project yet. Use Open Shared Data to create it.",
                )
                .xalign(0.0)
                .wrap(true)
                .build();
            empty.add_css_class("neo-muted");
            self.files_box.append(&empty);
            return;
        }
        if snapshot.files.is_empty() {
            let empty = gtk4::Label::builder()
                .label("The vault is ready but contains no safe files yet.")
                .xalign(0.0)
                .build();
            empty.add_css_class("neo-muted");
            self.files_box.append(&empty);
            return;
        }
        for file in snapshot.files {
            self.files_box.append(&build_file_row(
                snapshot.root.clone(),
                file,
                self.on_toast.clone(),
            ));
        }
        if snapshot.skipped_sensitive > 0 {
            let note = gtk4::Label::builder()
                .label(format!(
                    "{} sensitive file(s) hidden from this view.",
                    snapshot.skipped_sensitive
                ))
                .xalign(0.0)
                .build();
            note.add_css_class("neo-muted");
            self.files_box.append(&note);
        }
    }
}

#[derive(Clone)]
pub struct SharedDataStrip {
    pub root: gtk4::Box,
    runtime: AppRuntime,
    status: gtk4::Label,
    summary: gtk4::Label,
    last_scan: Rc<std::cell::Cell<f64>>,
    on_toast: Rc<dyn Fn(&str)>,
}

impl SharedDataStrip {
    pub fn new(runtime: AppRuntime, on_toast: Rc<dyn Fn(&str)>) -> Self {
        let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        root.add_css_class("neo-shared-strip");
        let label = gtk4::Label::new(Some("Shared Data"));
        label.add_css_class("neo-section-title");
        let status = make_pill("SCANNING", "pill-idle");
        let summary = gtk4::Label::builder()
            .label("Checking shared data vault...")
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        summary.add_css_class("neo-muted");
        let open_btn = make_icon_btn(
            "folder-open-symbolic",
            Some("Open Shared Data"),
            "Create and open project shared data folder",
            true,
        );
        let view_btn = make_icon_btn(
            "view-list-symbolic",
            Some("View Files"),
            "View shared files and redacted content",
            true,
        );
        let refresh_btn = make_icon_btn(
            "view-refresh-symbolic",
            Some("Refresh"),
            "Rescan shared data",
            true,
        );
        root.append(&label);
        root.append(&status);
        root.append(&summary);
        root.append(&open_btn);
        root.append(&view_btn);
        root.append(&refresh_btn);

        let strip = Self {
            root,
            runtime: runtime.clone(),
            status,
            summary,
            last_scan: Rc::new(std::cell::Cell::new(0.0)),
            on_toast: on_toast.clone(),
        };
        {
            let s = strip.clone();
            open_btn.connect_clicked(move |btn| {
                if let Some(win) = btn.root().and_then(|r| r.downcast::<gtk4::Window>().ok()) {
                    open_root(&win, &s.runtime, &s.on_toast);
                    s.refresh();
                }
            });
        }
        {
            let s = strip.clone();
            view_btn.connect_clicked(move |btn| {
                if let Some(win) = btn.root().and_then(|r| r.downcast::<gtk4::Window>().ok()) {
                    open_shared_files_dialog(&win, &s.runtime, s.on_toast.clone());
                }
            });
        }
        {
            let s = strip.clone();
            refresh_btn.connect_clicked(move |_| s.refresh());
        }
        strip.refresh();
        strip
    }

    pub fn refresh(&self) {
        self.last_scan.set(now_ts());
        let snapshot = snapshot_for(&self.runtime);
        self.status.set_text(snapshot.status_label());
        for cls in ["pill-verified", "pill-idle", "pill-stopped", "pill-error"] {
            self.status.remove_css_class(cls);
        }
        self.status.add_css_class(status_class(&snapshot));
        self.summary.set_text(&format!(
            "{} files  •  {} agents linked",
            snapshot.file_count(),
            snapshot.linked_agents,
        ));
        self.summary
            .set_tooltip_text(Some(&format!("{}\n{}", snapshot.root.display(), snapshot.summary_line())));
    }

    /// Refresh at most once every 15 seconds. Used by the office tick, which runs
    /// every second and should not rescan the filesystem on each frame.
    pub fn refresh_throttled(&self) {
        if now_ts() - self.last_scan.get() >= 15.0 {
            self.refresh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn shared_page_scan_is_project_scoped_and_hides_secrets() {
        let data = TempDir::new().unwrap();
        let project = TempDir::new().unwrap();
        let root =
            crate::shared_data::ensure_shared_root(data.path(), &project.path().to_string_lossy())
                .unwrap();
        std::fs::write(root.join("summary.md"), "Status: ready").unwrap();
        std::fs::write(root.join("token.txt"), "secret").unwrap();
        let snap = scan_shared_data(data.path(), &project.path().to_string_lossy(), 2);
        assert_eq!(snap.file_count(), 1);
        assert_eq!(snap.linked_agents, 2);
        assert!(snap.files.iter().all(|f| f.name != "token.txt"));
    }
}
