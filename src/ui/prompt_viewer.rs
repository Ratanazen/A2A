//! Reusable prompt visibility controls: one-line summaries, explicit reveal,
//! full editor modal, copy and edit actions. The complete prompt is never
//! truncated internally; only its visual presentation is collapsed.

use crate::ui::widgets::{make_icon_btn, make_toggle_icon_btn, set_icon_btn};
use gtk4::prelude::*;
use libadwaita::prelude::AdwWindowExt;
use std::rc::Rc;

pub fn prompt_summary(text: &str, max_chars: usize) -> String {
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if first.is_empty() {
        return "No prompt content.".into();
    }
    if first.chars().count() <= max_chars {
        first
    } else {
        let mut out: String = first.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn copy_text(text: &str) -> bool {
    if let Some(display) = gtk4::gdk::Display::default() {
        display.clipboard().set_text(text);
        true
    } else {
        false
    }
}

fn flash_label(button: &gtk4::Button, original: &str, message: &str) {
    set_icon_btn(button, "object-select-symbolic", Some(message), "Copy prompt");
    let btn = button.clone();
    let original = original.to_string();
    gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(1100), move || {
        set_icon_btn(&btn, "edit-copy-symbolic", Some(&original), "Copy prompt");
    });
}

fn animations_enabled() -> bool {
    gtk4::Settings::default()
        .map(|s| s.is_gtk_enable_animations())
        .unwrap_or(true)
}

/// Compact prompt block used in task lists and inspectors.
pub fn build_prompt_section(
    title: &str,
    prompt: &str,
    shared_instructions: &str,
    on_edit: Option<Rc<dyn Fn()>>,
) -> gtk4::Box {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 5);
    root.add_css_class("neo-prompt-block");

    let summary = prompt_summary(prompt, 118);
    let summary_lbl = gtk4::Label::builder()
        .label(&summary)
        .xalign(0.0)
        .ellipsize(gtk4::pango::EllipsizeMode::End)
        .selectable(true)
        .build();
    summary_lbl.add_css_class("neo-prompt-summary");
    root.append(&summary_lbl);

    let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let reveal_btn = make_toggle_icon_btn(
        "pan-down-symbolic",
        Some("Show Prompt"),
        "Reveal complete prompt",
        true,
    );
    let expand_btn = make_icon_btn(
        "view-fullscreen-symbolic",
        Some("Expand"),
        "Open complete prompt in editor",
        true,
    );
    let copy_btn = make_icon_btn(
        "edit-copy-symbolic",
        Some("Copy Prompt"),
        "Copy complete prompt",
        true,
    );
    controls.append(&reveal_btn);
    controls.append(&expand_btn);
    controls.append(&copy_btn);
    if let Some(edit) = &on_edit {
        let edit_btn = make_icon_btn(
            "document-edit-symbolic",
            Some("Edit Prompt"),
            "Edit this task prompt",
            true,
        );
        let edit_c = edit.clone();
        edit_btn.connect_clicked(move |_| edit_c());
        controls.append(&edit_btn);
    }
    root.append(&controls);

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
    tv.buffer().set_text(prompt);
    let scroll = gtk4::ScrolledWindow::builder()
        .min_content_height(70)
        .max_content_height(150)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    scroll.set_child(Some(&tv));
    revealer.set_child(Some(&scroll));
    root.append(&revealer);

    let prompt_owned = prompt.to_string();
    let shared_owned = shared_instructions.to_string();
    let title_owned = title.to_string();
    let on_edit_expand = on_edit.clone();
    let reveal_c = revealer.clone();
    let btn_c = reveal_btn.clone();
    reveal_btn.connect_toggled(move |btn| {
        let show = btn.is_active();
        reveal_c.set_reveal_child(show);
        set_icon_btn(
            btn_c.upcast_ref(),
            if show { "pan-up-symbolic" } else { "pan-down-symbolic" },
            Some(if show { "Hide Prompt" } else { "Show Prompt" }),
            "Reveal complete prompt",
        );
    });

    let prompt_expand = prompt_owned.clone();
    let shared_expand = shared_owned.clone();
    let title_expand = title_owned.clone();
    expand_btn.connect_clicked(move |btn| {
        if let Some(root) = btn.root().and_then(|r| r.downcast::<gtk4::Window>().ok()) {
            open_prompt_dialog(
                &root,
                &title_expand,
                &prompt_expand,
                &shared_expand,
                on_edit_expand.clone(),
            );
        }
    });

    let prompt_copy = prompt_owned;
    copy_btn.connect_clicked(move |btn| {
        if copy_text(&prompt_copy) {
            flash_label(btn, "Copy Prompt", "Copied ✓");
        } else {
            flash_label(btn, "Copy Prompt", "Clipboard unavailable");
        }
    });

    root
}

/// Dedicated full-prompt editor/viewer. Read-only by default; Edit launches the
/// caller's task editor, preserving the original prompt.
pub fn open_prompt_dialog(
    parent: &impl IsA<gtk4::Window>,
    title: &str,
    prompt: &str,
    shared_instructions: &str,
    on_edit: Option<Rc<dyn Fn()>>,
) {
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(860)
        .default_height(680)
        .title(format!("Prompt — {title}"))
        .build();
    win.add_css_class("neo-window");

    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let body = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(10)
        .margin_top(14)
        .margin_bottom(14)
        .margin_start(16)
        .margin_end(16)
        .build();

    let meta = gtk4::Label::builder()
        .label(format!(
            "{}  •  {} character(s)  •  Full prompt preserved",
            title,
            prompt.chars().count()
        ))
        .xalign(0.0)
        .build();
    meta.add_css_class("neo-muted");
    body.append(&meta);

    let tv = gtk4::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(8)
        .right_margin(8)
        .build();
    tv.add_css_class("neo-terminal");
    tv.buffer().set_text(prompt);
    let scroll = gtk4::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .min_content_height(280)
        .build();
    scroll.set_child(Some(&tv));
    body.append(&scroll);

    if !shared_instructions.trim().is_empty() {
        let shared_hdr = gtk4::Label::builder()
            .label("Shared project instructions")
            .xalign(0.0)
            .build();
        shared_hdr.add_css_class("neo-section-title");
        body.append(&shared_hdr);
        let shared_tv = gtk4::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk4::WrapMode::WordChar)
            .build();
        shared_tv.add_css_class("neo-terminal");
        shared_tv.buffer().set_text(shared_instructions);
        let shared_scroll = gtk4::ScrolledWindow::builder()
            .min_content_height(80)
            .max_content_height(140)
            .build();
        shared_scroll.set_child(Some(&shared_tv));
        body.append(&shared_scroll);
    }

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    actions.set_halign(gtk4::Align::End);
    let copy_btn = make_icon_btn(
        "edit-copy-symbolic",
        Some("Copy Prompt"),
        "Copy full prompt to clipboard",
        false,
    );
    let copy_text_owned = prompt.to_string();
    copy_btn.connect_clicked(move |btn| {
        if copy_text(&copy_text_owned) {
            set_icon_btn(btn, "object-select-symbolic", Some("Copied"), "Copied to clipboard");
            let b_c = btn.clone();
            gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(1400), move || {
                set_icon_btn(
                    &b_c,
                    "edit-copy-symbolic",
                    Some("Copy Prompt"),
                    "Copy full prompt to clipboard",
                );
            });
        }
    });
    actions.append(&copy_btn);
    if let Some(edit) = on_edit {
        let edit_btn = make_icon_btn(
            "document-edit-symbolic",
            Some("Edit Prompt"),
            "Edit prompt in composer",
            false,
        );
        let win_c = win.clone();
        edit_btn.connect_clicked(move |_| {
            win_c.close();
            edit();
        });
        actions.append(&edit_btn);
    }
    let close_btn = make_icon_btn(
        "window-close-symbolic",
        Some("Close"),
        "Close prompt viewer",
        false,
    );
    close_btn.add_css_class("suggested-action");
    let win_c = win.clone();
    close_btn.connect_clicked(move |_| win_c.close());
    actions.append(&close_btn);
    body.append(&actions);

    let scroll_body = gtk4::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    scroll_body.set_child(Some(&body));
    toolbar.set_content(Some(&scroll_body));
    win.set_content(Some(&toolbar));
    win.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_uses_first_line_and_preserves_meaning() {
        let text = "\n\nImplement OAuth callback validation with tests.\nSecond line detail.";
        assert_eq!(
            prompt_summary(text, 80),
            "Implement OAuth callback validation with tests."
        );
        assert!(prompt_summary(text, 20).ends_with('…'));
        assert_eq!(prompt_summary("", 80), "No prompt content.");
    }
}
