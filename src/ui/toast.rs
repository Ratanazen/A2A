//! Native GTK4 Rust/UI-inspired Toast notification component (`ToastType`, `ToastPosition`,
//! `ToastDirection`, `ToastHost`, and `show_toast`-compatible helpers).
//!
//! Styled after the shadcn / rust-ui Toast anatomy with semantic left accent bars,
//! glowing icon badges, title + optional description, close button, and smooth transitions
//! that honor the global `neo-reduced-motion` preference.

use crate::ui::widgets::make_icon_btn;
use gtk4::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

const MAX_VISIBLE_TOASTS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum ToastType {
    #[default]
    Default,
    Success,
    Error,
    Warning,
    Info,
    Loading,
}

impl ToastType {
    pub fn css_class(self) -> &'static str {
        match self {
            Self::Default => "neo-toast-default",
            Self::Success => "neo-toast-success",
            Self::Error => "neo-toast-error",
            Self::Warning => "neo-toast-warning",
            Self::Info => "neo-toast-info",
            Self::Loading => "neo-toast-loading",
        }
    }

    pub fn icon_name(self) -> &'static str {
        match self {
            Self::Default | Self::Info => "dialog-information-symbolic",
            Self::Success => "object-select-symbolic",
            Self::Error => "dialog-error-symbolic",
            Self::Warning => "dialog-warning-symbolic",
            Self::Loading => "view-refresh-symbolic",
        }
    }

    pub fn default_duration_ms(self) -> u64 {
        match self {
            Self::Error => 5500,
            Self::Warning => 4200,
            Self::Loading => 3800,
            Self::Default | Self::Success | Self::Info => 3200,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum ToastPosition {
    TopLeft,
    TopCenter,
    TopRight,
    #[default]
    BottomRight,
    BottomCenter,
    BottomLeft,
}

impl ToastPosition {
    fn alignments(self) -> (gtk4::Align, gtk4::Align) {
        match self {
            Self::TopLeft => (gtk4::Align::Start, gtk4::Align::Start),
            Self::TopCenter => (gtk4::Align::Center, gtk4::Align::Start),
            Self::TopRight => (gtk4::Align::End, gtk4::Align::Start),
            Self::BottomLeft => (gtk4::Align::Start, gtk4::Align::End),
            Self::BottomCenter => (gtk4::Align::Center, gtk4::Align::End),
            Self::BottomRight => (gtk4::Align::End, gtk4::Align::End),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum ToastDirection {
    TopDown,
    #[default]
    BottomUp,
}

/// Overlay container managing stacked floating toast notifications.
#[derive(Clone)]
pub struct ToastHost {
    overlay: gtk4::Overlay,
    stack: gtk4::Box,
    direction: ToastDirection,
}

impl ToastHost {
    pub fn new(position: ToastPosition, direction: ToastDirection) -> Self {
        let overlay = gtk4::Overlay::new();
        overlay.set_hexpand(true);
        overlay.set_vexpand(true);

        let (halign, valign) = position.alignments();
        let stack = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(8)
            .halign(halign)
            .valign(valign)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .build();
        stack.add_css_class("neo-toast-stack");
        overlay.add_overlay(&stack);
        overlay.set_measure_overlay(&stack, false);

        Self {
            overlay,
            stack,
            direction,
        }
    }

    pub fn widget(&self) -> &gtk4::Overlay {
        &self.overlay
    }

    pub fn set_child(&self, child: &impl IsA<gtk4::Widget>) {
        self.overlay.set_child(Some(child));
    }

    /// Infer semantic variant and concise title/description from any plain status string.
    pub fn notify(&self, message: &str) {
        let (variant, title, desc) = classify_toast(message);
        self.show_toast(variant, title, desc.as_deref());
    }

    /// Display a styled toast card matching the Rust/UI Toast anatomy.
    pub fn show_toast(
        &self,
        variant: ToastType,
        title: impl Into<String>,
        description: Option<&str>,
    ) {
        let title_str = title.into();
        let reduced_motion = self
            .overlay
            .root()
            .and_then(|r| r.downcast::<gtk4::Window>().ok())
            .is_some_and(|w| w.has_css_class("neo-reduced-motion"));
        let trans_ms = if reduced_motion { 0 } else { 200 };

        let revealer = gtk4::Revealer::builder()
            .transition_type(match self.direction {
                ToastDirection::TopDown => gtk4::RevealerTransitionType::SlideDown,
                ToastDirection::BottomUp => gtk4::RevealerTransitionType::SlideUp,
            })
            .transition_duration(trans_ms)
            .reveal_child(false)
            .build();

        let card = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(10)
            .valign(gtk4::Align::Center)
            .build();
        card.add_css_class("neo-toast-card");
        card.add_css_class(variant.css_class());

        let badge = gtk4::Box::builder()
            .valign(gtk4::Align::Start)
            .margin_top(1)
            .build();
        badge.add_css_class("neo-toast-badge");
        if variant == ToastType::Loading {
            let spinner = gtk4::Spinner::new();
            spinner.set_spinning(!reduced_motion);
            spinner.set_size_request(15, 15);
            badge.append(&spinner);
        } else {
            let ico = gtk4::Image::from_icon_name(variant.icon_name());
            ico.set_pixel_size(15);
            badge.append(&ico);
        }
        card.append(&badge);

        let text_col = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk4::Align::Center)
            .build();

        let title_lbl = gtk4::Label::builder()
            .label(&title_str)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk4::pango::WrapMode::WordChar)
            .max_width_chars(46)
            .build();
        title_lbl.add_css_class("neo-toast-title");
        text_col.append(&title_lbl);

        if let Some(d) = description
            && !d.trim().is_empty()
        {
            let desc_lbl = gtk4::Label::builder()
                .label(d.trim())
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk4::pango::WrapMode::WordChar)
                .max_width_chars(46)
                .build();
            desc_lbl.add_css_class("neo-toast-desc");
            text_col.append(&desc_lbl);
        }
        card.append(&text_col);

        let close_btn = make_icon_btn("window-close-symbolic", None, "Dismiss notification", true);
        close_btn.add_css_class("flat");
        close_btn.add_css_class("neo-toast-close");
        close_btn.set_valign(gtk4::Align::Start);
        card.append(&close_btn);

        revealer.set_child(Some(&card));
        match self.direction {
            ToastDirection::BottomUp => self.stack.append(&revealer),
            ToastDirection::TopDown => self.stack.prepend(&revealer),
        }

        // Prune overflow cards so rapid events remain compact and non-obtrusive.
        trim_stack(&self.stack, self.direction, MAX_VISIBLE_TOASTS);

        let dismissed = Rc::new(Cell::new(false));
        let dismiss_fn: Rc<dyn Fn()> = {
            let stack_d = self.stack.clone();
            let rev_d = revealer.clone();
            let flag = dismissed.clone();
            Rc::new(move || {
                if flag.replace(true) {
                    return;
                }
                rev_d.set_reveal_child(false);
                let stack_rm = stack_d.clone();
                let rev_rm = rev_d.clone();
                let delay = if trans_ms == 0 { 16 } else { trans_ms + 30 };
                gtk4::glib::timeout_add_local_once(
                    std::time::Duration::from_millis(u64::from(delay)),
                    move || {
                        if rev_rm.parent().as_ref() == Some(stack_rm.upcast_ref()) {
                            stack_rm.remove(&rev_rm);
                        }
                    },
                );
            })
        };

        let dismiss_clk = dismiss_fn.clone();
        close_btn.connect_clicked(move |_| dismiss_clk());

        let rev_show = revealer.clone();
        gtk4::glib::idle_add_local_once(move || {
            rev_show.set_reveal_child(true);
        });

        let dismiss_tm = dismiss_fn;
        gtk4::glib::timeout_add_local_once(
            std::time::Duration::from_millis(variant.default_duration_ms()),
            move || dismiss_tm(),
        );
    }
}

fn trim_stack(stack: &gtk4::Box, direction: ToastDirection, max_visible: usize) {
    let mut children = Vec::new();
    let mut cur = stack.first_child();
    while let Some(child) = cur {
        cur = child.next_sibling();
        children.push(child);
    }
    while children.len() > max_visible {
        let victim = match direction {
            ToastDirection::BottomUp => children.remove(0),
            ToastDirection::TopDown => children.pop().expect("len checked"),
        };
        if victim.parent().as_ref() == Some(stack.upcast_ref()) {
            stack.remove(&victim);
        }
    }
}

/// Classify a plain-text status string into a Rust/UI `ToastType`, title, and optional description.
pub fn classify_toast(msg: &str) -> (ToastType, String, Option<String>) {
    let trimmed = msg.trim();
    if trimmed.is_empty() {
        return (ToastType::Info, "Notification".to_string(), None);
    }
    let lower = trimmed.to_ascii_lowercase();
    let variant = if lower.contains("failed")
        || lower.contains("error")
        || lower.contains("cannot")
        || lower.contains("blocked")
        || lower.contains("unable")
        || lower.contains("unavailable")
        || lower.contains("not found")
        || lower.contains("rejected")
        || lower.contains("conflicts detected")
        || lower.contains("missing")
    {
        ToastType::Error
    } else if lower.contains("warning")
        || lower.contains("paused")
        || lower.contains("rate limit")
        || lower.contains("offline")
        || lower.contains("empty")
        || lower.contains("stopped")
        || lower.contains("select at least")
    {
        ToastType::Warning
    } else if lower.contains("starting")
        || lower.contains("checking")
        || lower.contains("refreshing")
        || lower.contains("verifying")
        || lower.contains("spawning")
    {
        ToastType::Loading
    } else if lower.contains("copied")
        || lower.contains("saved")
        || lower.contains("updated")
        || lower.contains("created")
        || lower.contains("added")
        || lower.contains("enabled")
        || lower.contains("clean")
        || lower.contains("ready")
        || lower.contains("completed")
        || lower.contains("exported")
        || lower.contains("switched")
        || lower.contains("removed")
        || lower.contains("deleted")
        || lower.contains("approved")
        || lower.contains("auto permission on")
        || lower.contains("sent")
    {
        ToastType::Success
    } else {
        ToastType::Info
    };

    if let Some((first, rest)) = trimmed.split_once('\n') {
        let rest_clean = rest.trim();
        return (
            variant,
            first.trim().to_string(),
            (!rest_clean.is_empty()).then(|| rest_clean.to_string()),
        );
    }

    if trimmed.len() > 54 {
        for sep in [" — ", ": ", ". "] {
            if let Some(pos) = trimmed.find(sep)
                && (12..=56).contains(&pos)
            {
                let head = trimmed[..pos].trim();
                let tail = trimmed[pos + sep.len()..].trim();
                if !head.is_empty() && !tail.is_empty() {
                    return (variant, head.to_string(), Some(tail.to_string()));
                }
            }
        }
    }

    (variant, trimmed.to_string(), None)
}

#[cfg(test)]
mod tests {
    use super::{ToastType, classify_toast};

    #[test]
    fn classifies_toast_variants_and_splits_detail() {
        assert_eq!(
            classify_toast("Copied redacted shared data content.").0,
            ToastType::Success
        );
        assert_eq!(
            classify_toast("Save failed: database locked").0,
            ToastType::Error
        );
        assert_eq!(
            classify_toast("Auto Permission OFF (manual approval gates restored).").0,
            ToastType::Info
        );
        assert_eq!(
            classify_toast("Agent Paused due to quota limit").0,
            ToastType::Warning
        );
        assert_eq!(
            classify_toast("Starting interactive login session...").0,
            ToastType::Loading
        );

        let (v, title, desc) = classify_toast(
            "Workspace switched: /home/reny/Projects/A2A is now the active directory",
        );
        assert_eq!(v, ToastType::Success);
        assert_eq!(title, "Workspace switched");
        assert!(desc.as_deref().unwrap_or("").contains("/home/reny/Projects/A2A"));
    }
}
