//! The Preferences window: where screenshots are saved and in what format, the screenshot
//! key, one window or a window each time, and running in the background.

use crate::i18n::{self, tr};
use crate::background;
use crate::models::{read_setting, write_setting};
use crate::widgets::*;
use egui::{Align2, Color32, CornerRadius, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use egui_phosphor::regular as ic;
use std::path::PathBuf;

const SAVE_DIR: &str = "save_directory";
const SAVE_FORMAT: &str = "save_format";
const UPDATE_CHECK: &str = "update_check";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format {
    Png,
    Jpeg,
    Webp,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Png, Format::Jpeg, Format::Webp];

    pub fn ext(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Webp => "webp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Webp => "WebP",
        }
    }

    fn from_key(s: &str) -> Option<Format> {
        Format::ALL.into_iter().find(|f| f.ext() == s)
    }
}

/// The user's preferences other than running in the background, which `background` keeps.
pub struct Preferences {
    /// Where the save dialog opens for a screenshot or a pasted picture.
    pub save_dir: Option<PathBuf>,
    pub format: Format,
    /// Look on GitHub for a newer version once a day. On unless turned off.
    pub check_updates: bool,
    /// A screenshot or a file opens in the window that is open, not in a new one. On unless
    /// turned off.
    pub one_window: bool,
}

impl Preferences {
    pub fn load() -> Self {
        let save_dir = read_setting(SAVE_DIR).filter(|s| !s.is_empty()).map(PathBuf::from);
        let format = read_setting(SAVE_FORMAT).and_then(|s| Format::from_key(&s)).unwrap_or(Format::Png);
        let check_updates = read_setting(UPDATE_CHECK).is_none_or(|v| v != "off");
        let one_window = crate::instance::wanted();
        Preferences { save_dir, format, check_updates, one_window }
    }

    fn save(&self) {
        let _ = write_setting(SAVE_DIR, &self.save_dir.as_ref().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default());
        let _ = write_setting(SAVE_FORMAT, self.format.ext());
        let _ = write_setting(UPDATE_CHECK, if self.check_updates { "on" } else { "off" });
        let _ = write_setting(crate::instance::SETTING, if self.one_window { "on" } else { "off" });
    }
}

/// The window, and the shortcut instructions it can open (where the system needs them).
#[derive(Default)]
pub struct Window {
    pub open: bool,
    help: bool,
    /// The user turned the video codec on: the program asks about it and downloads it.
    pub wants_codec: bool,
    /// The user asked to read the licence of the video codec.
    pub wants_license: bool,
}

impl Window {
    /// Opens the shortcut instructions over the window.
    pub fn show_help(&mut self) {
        self.help = true;
    }
}

/// The command a keyboard shortcut runs to take a screenshot with this program.
fn capture_command() -> String {
    let exe = std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| crate::APP_ID.to_string());
    let exe = if exe.contains(' ') { format!("\"{exe}\"") } else { exe };
    format!("{exe} --capture")
}

/// What the window has to say to the program.
pub enum Told {
    /// Text to put on the clipboard: the user asked to copy it.
    Copy(String),
    /// A short notice to show.
    Notice(String),
}

/// Draws the window.
pub fn ui(win: &mut Window, ui: &mut Ui, full: Rect, prefs: &mut Preferences, bg: &mut Option<background::Prefs>) -> Option<Told> {
    if !win.open {
        return None;
    }
    let ctx = ui.ctx().clone();
    shade(&ctx, "prefs-shade", full);
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if win.help {
            win.help = false;
        } else {
            win.open = false;
        }
    }
    if win.help {
        return help_ui(win, &ctx, full).map(Told::Copy);
    }

    let mut close = false;
    let mut changed = false;
    // set only where the screen can be recorded
    #[cfg_attr(not(any(target_os = "linux", windows)), allow(unused_mut))]
    let mut codec_removed: Option<std::io::Result<()>> = None;
    let mut bg_new = *bg;
    let w = (full.width() - 40.0).min(560.0);
    egui::Area::new(Id::new("prefs")).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(&ctx, |ui| {
        frame().show(ui, |ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
            close = header(ui, tr("Preferences"));
            // the window may be lower than its rows are tall
            let room = (full.height() - 130.0).max(200.0);
            egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
                ui.set_width(ui.available_width());

                section_title(ui, tr("Interface"));
                let rows = card_rows(ui, &[58.0, 58.0]);
                two_lines(ui, rows[0], tr("Language"), tr("The language of the menus and messages"));
                let names: Vec<&str> = i18n::ALL.iter().map(|l| l.name()).collect();
                let now = i18n::ALL.iter().position(|l| *l == i18n::lang()).unwrap_or(0);
                if let Some(i) = segments(ui, rows[0], "prefs-language", &names, 84.0, now) {
                    i18n::set(i18n::ALL[i]);
                    let _ = write_setting(i18n::KEY, i18n::ALL[i].code());
                }
                two_lines(ui, rows[1], tr("Open in One Window"), tr("A new screenshot or file opens in the window that is already open"));
                let was = prefs.one_window;
                switch(ui, pos2(rows[1].right() - 14.0, rows[1].center().y), Id::new("prefs-one-window"), &mut prefs.one_window);
                changed |= was != prefs.one_window;

                ui.add_space(10.0);
                section_title(ui, tr("Screenshots"));
                let rows = card_rows(ui, &[58.0]);
                let r = rows[0];
                let resp = ui.interact(r, Id::new("prefs-dir"), Sense::click());
                hover_fill(ui, r, &resp);
                two_lines(ui, r, tr("Save Folder"), tr("Where the save dialog opens for a screenshot"));
                let name = prefs.save_dir.as_ref().and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()).or_else(|| Some(d.to_string_lossy().into_owned()))).unwrap_or_else(|| tr("Not set").into());
                icon(ui, pos2(r.right() - 22.0, r.center().y), ic::CARET_RIGHT, 16.0, TEXT);
                ui.painter().text(pos2(r.right() - 40.0, r.center().y), Align2::RIGHT_CENTER, &name, regular(14.0), DIM);
                let resp = resp.on_hover_text(prefs.save_dir.as_ref().map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|| tr("The system's choice").into()));
                if resp.clicked() {
                    let mut dlg = rfd::FileDialog::new();
                    if let Some(d) = &prefs.save_dir {
                        dlg = dlg.set_directory(d);
                    }
                    if let Some(d) = dlg.pick_folder() {
                        prefs.save_dir = Some(d);
                        changed = true;
                    }
                }

                ui.add_space(8.0);
                if cfg!(windows) {
                    if let Some(b) = &mut bg_new {
                        let rows = card_rows(ui, &[58.0]);
                        two_lines(ui, rows[0], tr("Use Print Screen Key"), tr("Print Screen opens Skrinchik instead of the Snipping Tool"));
                        switch(ui, pos2(rows[0].right() - 14.0, rows[0].center().y), Id::new("prefs-prtsc"), &mut b.print_screen);
                    }
                } else if cfg!(target_os = "linux") {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                    ui.painter().rect_filled(r, CornerRadius::same(12), if resp.hovered() { BTN_HOVER } else { CARD });
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, tr("Screenshot Shortcut"), bold(14.5), TEXT);
                    if resp.clicked() {
                        win.help = true;
                    }
                }

                #[cfg(any(target_os = "linux", windows))]
                if crate::codec::available() {
                    ui.add_space(10.0);
                    section_title(ui, tr("Screen Recording"));
                    let rows = card_rows(ui, &[58.0, 58.0]);
                    // the words Cisco's licence asks for, where the codec is turned on and off
                    two_lines(ui, rows[0], tr("H.264 Video Codec"), crate::codec::NOTICE);
                    let was = crate::codec::installed();
                    let mut on = was;
                    switch(ui, pos2(rows[0].right() - 14.0, rows[0].center().y), Id::new("prefs-codec"), &mut on);
                    if on && !was {
                        win.wants_codec = true;
                    } else if was && !on {
                        codec_removed = Some(crate::codec::remove());
                    }
                    let resp = ui.interact(rows[1], Id::new("prefs-codec-license"), Sense::click());
                    hover_fill(ui, rows[1], &resp);
                    two_lines(ui, rows[1], tr("Licence of the Codec"), tr("The terms Cisco provides it on"));
                    icon(ui, pos2(rows[1].right() - 22.0, rows[1].center().y), ic::CARET_RIGHT, 16.0, TEXT);
                    if resp.clicked() {
                        win.wants_license = true;
                    }
                }

                ui.add_space(10.0);
                section_title(ui, tr("Save Options"));
                let rows = card_rows(ui, &[58.0]);
                let r = rows[0];
                two_lines(ui, r, tr("Image Format"), tr("Offered first when saving"));
                let labels: Vec<&str> = Format::ALL.iter().map(|f| f.label()).collect();
                let now = Format::ALL.iter().position(|f| *f == prefs.format).unwrap_or(0);
                if let Some(i) = segments(ui, r, "prefs-format", &labels, 64.0, now) {
                    prefs.format = Format::ALL[i];
                    changed = true;
                }

                ui.add_space(10.0);
                section_title(ui, tr("Updates"));
                let rows = card_rows(ui, &[58.0]);
                two_lines(ui, rows[0], tr("Check for Updates"), tr("Looks on GitHub for a newer version once a day"));
                let was = prefs.check_updates;
                switch(ui, pos2(rows[0].right() - 14.0, rows[0].center().y), Id::new("prefs-updates"), &mut prefs.check_updates);
                changed |= was != prefs.check_updates;

                if let Some(b) = &mut bg_new {
                    ui.add_space(10.0);
                    section_title(ui, tr("Background"));
                    // on Linux the background process is there for the tray icon alone, so
                    // the icon cannot be hidden
                    let rows = card_rows(ui, if cfg!(windows) { &[58.0, 58.0] } else { &[58.0] });
                    let about = if background::tray_missing() { tr("No tray on this desktop: on GNOME, turn on AppIndicator") } else { tr("Keeps the program ready for a screenshot") };
                    two_lines(ui, rows[0], background::autostart_label(), about);
                    switch(ui, pos2(rows[0].right() - 14.0, rows[0].center().y), Id::new("prefs-autostart"), &mut b.autostart);
                    if cfg!(windows) {
                        two_lines(ui, rows[1], tr("Hide Tray Icon"), tr("The program keeps running in the background"));
                        switch(ui, pos2(rows[1].right() - 14.0, rows[1].center().y), Id::new("prefs-tray"), &mut b.hide_tray);
                    }
                }
            });
        });
    });
    if changed {
        prefs.save();
    }
    if bg_new != *bg {
        if let Some(b) = &bg_new {
            background::apply(b);
        }
        *bg = bg_new;
    }
    // the windows of the codec take the place of this one
    if close || win.wants_codec || win.wants_license {
        win.open = false;
    }
    match codec_removed {
        Some(Ok(())) => Some(Told::Notice(tr("The video codec is removed").into())),
        Some(Err(e)) => Some(Told::Notice(crate::i18n::trf("Couldn't remove the video codec: {}", &[&e]))),
        None => None,
    }
}

/// A row of choices at the right of the card row `r`, one of them chosen: PNG | JPEG | WebP.
/// Returns the one the user has just chosen instead.
fn segments(ui: &mut Ui, r: Rect, id: &str, labels: &[&str], bw: f32, chosen: usize) -> Option<usize> {
    let bh = 30.0;
    let left = r.right() - 12.0 - bw * labels.len() as f32;
    let group = Rect::from_min_size(pos2(left, r.center().y - bh / 2.0), vec2(bw * labels.len() as f32, bh));
    ui.painter().rect_filled(group, CornerRadius::same(8), CARD_SEP);
    let mut picked = None;
    for (i, label) in labels.iter().enumerate() {
        let b = Rect::from_min_size(pos2(left + i as f32 * bw, group.top()), vec2(bw, bh)).shrink(2.0);
        let resp = ui.interact(b, Id::new((id, i)), Sense::click());
        let on = i == chosen;
        let fill = if on {
            BTN_SEL
        } else if resp.hovered() {
            BTN_HOVER
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(b, CornerRadius::same(6), fill);
        ui.painter().text(b.center(), Align2::CENTER_CENTER, *label, semibold(13.0), TEXT);
        if resp.clicked() && !on {
            picked = Some(i);
        }
    }
    picked
}

/// How to bind a key to a screenshot on Linux, where a program can't take a key for itself.
fn help_ui(win: &mut Window, ctx: &egui::Context, full: Rect) -> Option<String> {
    let mut copy = None;
    let mut close = false;
    let cmd = capture_command();
    let w = (full.width() - 40.0).min(560.0);
    egui::Area::new(Id::new("prefs-help")).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
        frame().show(ui, |ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
            close = header(ui, tr("Shortcut Setup"));
            let room = (full.height() - 160.0).max(200.0);
            egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let text = |ui: &mut Ui, s: &str| {
                    ui.label(egui::RichText::new(s).font(regular(14.0)).color(TEXT));
                };
                text(ui, tr("To take a screenshot with Skrinchik from anywhere, give it a keyboard shortcut in the system settings:"));
                ui.add_space(6.0);
                ui.label(egui::RichText::new("GNOME").font(bold(14.5)).color(TEXT));
                text(ui, tr("1. Open Settings → Keyboard → View and Customize Shortcuts → Custom Shortcuts."));
                text(ui, tr("2. Click + to add a shortcut."));
                text(ui, tr("3. Name it, for example, Screenshot with Skrinchik."));
                text(ui, tr("4. For the command, copy the one below."));
                text(ui, tr("5. Set the shortcut, for example Ctrl+Print, which is free by default."));
                ui.add_space(6.0);
                ui.label(egui::RichText::new("KDE Plasma").font(bold(14.5)).color(TEXT));
                text(ui, tr("System Settings → Keyboard → Shortcuts → Add New → Command or Script, with the command below."));
                ui.add_space(12.0);
                ui.label(egui::RichText::new(tr("Command")).font(bold(14.5)).color(TEXT));
                ui.label(egui::RichText::new(tr("Opens the screenshot picker; the picture opens in a window of its own")).font(regular(12.5)).color(DIM));
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(10), CARD);
                let text_r = Rect::from_min_max(r.min + vec2(12.0, 0.0), pos2(r.right() - 46.0, r.bottom()));
                ui.painter().with_clip_rect(text_r).text(pos2(text_r.left(), r.center().y), Align2::LEFT_CENTER, &cmd, egui::FontId::monospace(13.0), TEXT);
                if round_icon_button(ui, Rect::from_center_size(pos2(r.right() - 22.0, r.center().y), vec2(30.0, 30.0)), Id::new("prefs-copy"), ic::COPY, 15.0, false, None, true).on_hover_text(tr("Copy")).clicked() {
                    copy = Some(cmd.clone());
                }
            });
        });
    });
    if close {
        win.help = false;
    }
    copy
}

pub(crate) fn frame() -> egui::Frame {
    egui::Frame::new().fill(SIDEBAR).corner_radius(CornerRadius::same(14)).inner_margin(egui::Margin::same(20)).stroke(Stroke::new(1.0, Color32::from_rgb(0x4a, 0x4a, 0x4e)))
}

/// The title in the middle and a close button at the right; true when the button is clicked.
pub(crate) fn header(ui: &mut Ui, title: &str) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    ui.painter().text(r.center(), Align2::CENTER_CENTER, title, bold(16.0), TEXT);
    let close = round_icon_button(ui, Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(28.0, 28.0)), Id::new(("prefs-close", title)), ic::X, 14.0, false, Some(BTN), true).clicked();
    ui.add_space(6.0);
    close
}

fn two_lines(ui: &Ui, r: Rect, title: &str, sub: &str) {
    ui.painter().text(pos2(r.left() + 14.0, r.center().y - 9.0), Align2::LEFT_CENTER, title, regular(14.5), TEXT);
    ui.painter().text(pos2(r.left() + 14.0, r.center().y + 11.0), Align2::LEFT_CENTER, sub, regular(12.0), DIM);
}

fn hover_fill(ui: &Ui, r: Rect, resp: &egui::Response) {
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(12), Color32::from_white_alpha(8));
    }
}

pub(crate) fn shade(ctx: &egui::Context, id: &str, full: Rect) {
    egui::Area::new(Id::new(id)).order(egui::Order::Middle).fixed_pos(full.min).show(ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(full.size(), Sense::click_and_drag());
        ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(120));
    });
}
