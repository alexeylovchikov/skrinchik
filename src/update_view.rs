//! Menu → Check for Updates: the look at GitHub once a day when the program starts, the notice
//! about a newer version and the window with what is new in it — and, where the program was
//! installed from the MSI or from the RPM of RHEL, the button that downloads the new one,
//! checks it and installs it; on RHEL then the one that starts the new version.

use crate::i18n::{tr, trf};
use crate::models::{human_size, read_setting, write_setting};
use crate::preferences::{frame, header, shade};
use crate::update::{self, Pack, Release, Step};
use crate::widgets::*;
use egui::{Align2, Color32, CornerRadius, Id, Rect, RichText, Stroke, Ui, vec2};
use std::sync::mpsc::Receiver;

/// The running version.
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// When the program last looked, in seconds since 1970.
const CHECKED: &str = "update_checked";
/// The version the user does not want to be told about at start.
const SKIP: &str = "update_skip";

const GREEN: Color32 = Color32::from_rgb(0x57, 0xc9, 0x7b);
const RED: Color32 = Color32::from_rgb(0xf0, 0x6a, 0x6a);

#[derive(Default)]
pub struct State {
    /// The answer on its way, and whether the user asked (errors are then shown).
    wait: Option<(Receiver<Result<Release, String>>, bool)>,
    /// The latest release known, whatever its version.
    latest: Option<Release>,
    error: Option<String>,
    /// The window is open.
    pub open: bool,
    /// The program looked by itself since it was started.
    looked: bool,
    /// The outcome of an update installed after the program closed was looked at.
    msi_told: bool,
    /// Installing the update: the steps from the thread, and the last one.
    install: Option<(Receiver<Step>, Step)>,
    /// How the program was installed, when a picture of the window shows another way than
    /// the real one. Nothing is downloaded or installed then.
    shown_as: Option<Pack>,
}

/// What the window asks of the program.
pub enum Event {
    Toast(String),
    /// The installer goes on once the program has closed.
    Quit,
    /// The new version is installed: start it and close this one.
    Restart,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Whether it is time for the program to look by itself: once a day, and at once on a clock
/// that went back.
pub fn due(now: i64, checked: Option<i64>) -> bool {
    checked.is_none_or(|at| now - at >= update::EVERY_SECS || at > now)
}

impl State {
    /// A newer version than the running one.
    pub fn found(&self) -> Option<&Release> {
        self.latest.as_ref().filter(|r| update::newer(&r.version, VERSION))
    }

    /// The line of the app menu.
    pub fn menu_label(&self) -> String {
        match self.found() {
            Some(r) => trf("Update to {}…", &[&r.version]),
            None => tr("Check for Updates…").to_string(),
        }
    }

    fn start_check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.wait.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::fetch(update::API));
            ctx.request_repaint();
        });
        self.wait = Some((rx, manual));
        self.error = None;
    }

    /// The line of the menu was chosen: the window opens, and GitHub is asked unless a newer
    /// version is already known.
    pub fn from_menu(&mut self, ctx: &egui::Context) {
        self.open = true;
        if self.found().is_none() && self.shown_as.is_none() {
            self.start_check(ctx, true);
        }
    }

    /// Every frame: look once a day by itself, when `auto` allows it, and take the answer when
    /// it comes. `quiet` is a run that takes a picture of the window, or a test: nothing is
    /// asked and nothing is written. Returns a notice to show.
    pub fn tick(&mut self, ctx: &egui::Context, quiet: bool, auto: bool) -> Option<String> {
        if quiet {
            return None;
        }
        // the update the script installed after the program closed did not go in
        if !self.msi_told {
            self.msi_told = true;
            if let Some((code, log)) = update::take_failed_msi() {
                return Some(trf("The update was not installed: Windows Installer ended with code {}. Its log: {}", &[&code, &log.display()]));
            }
        }
        if !self.looked && auto {
            self.looked = true;
            if due(now(), read_setting(CHECKED).and_then(|s| s.parse().ok())) {
                self.start_check(ctx, false);
            }
        }
        let (rx, manual) = self.wait.as_ref()?;
        let manual = *manual;
        let answer = rx.try_recv().ok()?;
        self.wait = None;
        // a failure counts too: a network that GitHub refuses is not asked again at once
        let _ = write_setting(CHECKED, &now().to_string());
        match answer {
            Ok(r) => {
                let news = update::newer(&r.version, VERSION) && read_setting(SKIP).as_deref() != Some(r.version.as_str());
                let notice = (news && !manual && !self.open).then(|| trf("Skrinchik {} is available: see Update in the menu", &[&r.version]));
                self.latest = Some(r);
                notice
            }
            // said only to the one who asked: the look at start fails silently
            Err(e) => {
                if manual {
                    self.error = Some(e);
                }
                None
            }
        }
    }

    /// For a picture of the window: a state it can be in, with nothing asked of the network.
    pub fn show_as(&mut self, what: &str) {
        let release = Release {
            version: "9.9.0".into(),
            url: format!("https://github.com/{}/releases/tag/v9.9.0", update::REPO),
            body: "## What's new\n\n### New\n- **Check for Updates** in the app menu looks on GitHub for a newer version and shows what is new in it.\n- Windows: **Install** downloads the installer, checks it and installs it.\n\n### Fixed\n- A picture pasted twice was laid over itself.\n".into(),
            assets: vec![
                (update::SUMS.to_string(), format!("https://github.com/{}/releases/download/v9.9.0/{}", update::REPO, update::SUMS)),
                ("skrinchik-9.9.0-windows-x64.msi".to_string(), format!("https://github.com/{}/releases/download/v9.9.0/skrinchik-9.9.0-windows-x64.msi", update::REPO)),
            ],
        };
        self.open = true;
        self.shown_as = Some(Pack::Unknown);
        match what {
            "none" => self.latest = Some(Release { version: VERSION.into(), ..release }),
            "error" => self.error = Some(trf("the server answered {}", &[&500])),
            "install" => {
                let (_, rx) = std::sync::mpsc::channel();
                (self.latest, self.shown_as, self.install) = (Some(release), Some(Pack::Msi), Some((rx, Step::Downloading(4_200_000))));
            }
            "msi" => (self.latest, self.shown_as) = (Some(release), Some(Pack::Msi)),
            "rpm" | "rpm-done" => {
                let mut release = release;
                release.assets.push(("skrinchik-9.9.0-1.el10.x86_64.rpm".to_string(), format!("https://github.com/{}/releases/download/v9.9.0/skrinchik-9.9.0-1.el10.x86_64.rpm", update::REPO)));
                (self.latest, self.shown_as) = (Some(release), Some(Pack::Rpm(10)));
                if what == "rpm-done" {
                    let (_, rx) = std::sync::mpsc::channel();
                    self.install = Some((rx, Step::Done));
                }
            }
            _ => self.latest = Some(release),
        }
    }

    /// Download the installer, check it and hand it over, on a thread.
    fn start_install(&mut self, ctx: &egui::Context, r: Release, pack: Pack) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            update::install(&r, pack, &|step| {
                let _ = tx.send(step);
                ctx.request_repaint();
            });
        });
        self.install = Some((rx, Step::Downloading(0)));
    }

    /// Draws the window.
    pub fn ui(&mut self, ui: &mut Ui, full: Rect) -> Option<Event> {
        if !self.open {
            return None;
        }
        let ctx = ui.ctx().clone();
        if let Some((rx, step)) = self.install.as_mut() {
            while let Ok(s) = rx.try_recv() {
                *step = s;
            }
        }
        let step = self.install.as_ref().map(|(_, s)| s.clone());
        let busy = matches!(step, Some(Step::Downloading(_) | Step::Checking | Step::Installing | Step::HandedOver));
        // the installer goes on as administrator once the program has closed
        let quit = step == Some(Step::HandedOver) && self.shown_as.is_none();
        let pack = self.shown_as.unwrap_or_else(update::pack);
        let checking = self.wait.is_some();
        let found = self.found().cloned();
        let latest = self.latest.as_ref().map(|r| r.version.clone());
        let asset = found.as_ref().and_then(|r| r.asset_for(pack).cloned());
        let installable = (update::can_install(pack) || matches!(self.shown_as, Some(Pack::Msi | Pack::Rpm(_)))) && asset.is_some() && found.as_ref().is_some_and(|r| r.assets.iter().any(|(n, _)| n == update::SUMS));
        let done = step == Some(Step::Done);
        let (mut close, mut skip, mut again, mut install, mut restart) = (false, false, false, false, false);
        let mut open_url: Option<String> = None;

        shade(&ctx, "update-shade", full);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        let w = (full.width() - 40.0).min(560.0);
        egui::Area::new(Id::new("update")).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(&ctx, |ui| {
            frame().show(ui, |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                ui.spacing_mut().button_padding = vec2(16.0, 7.0);
                close |= header(ui, tr("Check for Updates"));
                let say = |ui: &mut Ui, text: &str, size: f32, color: Color32| {
                    ui.add(egui::Label::new(RichText::new(text).font(regular(size)).color(color)).wrap());
                };
                let button = |ui: &mut Ui, label: &str, primary: bool, enabled: bool| {
                    let b = egui::Button::new(RichText::new(label).font(bold(14.0)).color(TEXT)).fill(if primary { ACCENT } else { BTN }).corner_radius(CornerRadius::same(16)).min_size(vec2(0.0, 34.0));
                    ui.add_enabled(enabled, b).clicked()
                };
                if checking {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(18.0).color(TEXT));
                        say(ui, tr("Looking for a newer version on GitHub…"), 14.0, TEXT);
                    });
                } else if let Some(e) = &self.error {
                    say(ui, &trf("Could not check: {}", &[&e]), 14.0, RED);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        again = button(ui, tr("Check Again"), true, true);
                        if button(ui, tr("The Releases on GitHub"), false, true) {
                            open_url = Some(format!("https://github.com/{}/releases", update::REPO));
                        }
                    });
                } else if let Some(r) = &found {
                    ui.label(RichText::new(trf("Skrinchik {} is available", &[&r.version])).font(bold(17.0)).color(TEXT));
                    say(ui, &trf("You have {}.", &[&VERSION]), 13.5, DIM);
                    ui.add_space(2.0);
                    let how = match &asset {
                        Some(_) if installable && matches!(pack, Pack::Rpm(_)) => tr("Install downloads the package, checks it against the release's checksums and installs it with dnf without questions; the system asks for your password. Then restart Skrinchik. Save or copy your picture first: what is open is not kept."),
                        Some(_) if installable => tr("Install downloads the installer and checks it against the release's checksums. Windows asks to allow it; then Skrinchik closes, the update is installed without questions and Skrinchik starts again. Save or copy your picture first: what is open is not kept."),
                        Some(_) => tr("The file is downloaded by your browser. Close Skrinchik, then install it the way you installed this version."),
                        None => tr("The release page lists the files for every system."),
                    };
                    say(ui, how, 12.5, DIM);
                    // how far the installation got
                    if let Some(s) = &step {
                        ui.add_space(6.0);
                        let (text, color) = match s {
                            Step::Downloading(n) if *n > 0 => (trf("Downloading the installer… {}", &[&human_size(*n)]), TEXT),
                            Step::Downloading(_) => (tr("Downloading the installer…").to_string(), TEXT),
                            Step::Checking => (tr("Checking the installer…").to_string(), TEXT),
                            Step::Installing if matches!(pack, Pack::Rpm(_)) => (tr("Installing — enter your password in the window of the system…").to_string(), TEXT),
                            Step::Installing => (tr("Installing — allow it in the window of Windows…").to_string(), TEXT),
                            Step::HandedOver => (tr("Skrinchik closes now; the update is installed and Skrinchik starts again.").to_string(), TEXT),
                            Step::Done => (trf("Skrinchik {} is installed. Restart the program to use it.", &[&r.version]), GREEN),
                            Step::Failed(e) => (trf("Could not install: {}", &[&e]), RED),
                        };
                        ui.horizontal_wrapped(|ui| {
                            if busy {
                                ui.add(egui::Spinner::new().size(16.0).color(TEXT));
                            }
                            say(ui, &text, 14.0, color);
                        });
                    }
                    ui.add_space(8.0);
                    let (left, right, y) = (ui.max_rect().left(), ui.max_rect().right(), ui.cursor().top());
                    ui.painter().hline(left..=right, y, Stroke::new(1.0, SEP));
                    ui.add_space(8.0);
                    crate::changelog::notes(ui, r.notes(), (full.height() - 380.0).clamp(90.0, 300.0));
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        if done {
                            restart = button(ui, tr("Restart Skrinchik"), true, true);
                            return;
                        }
                        match &asset {
                            Some((_, url)) if installable => {
                                install = button(ui, &trf("Install {}", &[&r.version]), true, !busy);
                                if button(ui, tr("Download in the Browser"), false, true) {
                                    open_url = Some(url.clone());
                                }
                            }
                            Some((_, url)) => {
                                if button(ui, tr("Download"), true, true) {
                                    open_url = Some(url.clone());
                                }
                                if button(ui, tr("Release Page"), false, true) {
                                    open_url = Some(r.url.clone());
                                }
                            }
                            None => {
                                if button(ui, tr("Open the Release Page"), true, true) {
                                    open_url = Some(r.url.clone());
                                }
                            }
                        }
                        skip = button(ui, tr("Skip This Version"), false, !busy);
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(egui_phosphor::regular::CHECK_CIRCLE).font(icon_font(18.0)).color(GREEN));
                        say(ui, &trf("Skrinchik {} is the latest version.", &[&VERSION]), 15.0, GREEN);
                    });
                    if let Some(v) = latest.as_ref().filter(|v| *v != VERSION) {
                        say(ui, &trf("The latest release is {}: this build is newer.", &[&v]), 13.5, DIM);
                    }
                    ui.add_space(8.0);
                    again = button(ui, tr("Check Again"), false, true);
                }
            });
        });
        if let Some(url) = open_url {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
        let mut event = None;
        if again && self.shown_as.is_none() {
            self.start_check(&ctx, true);
        }
        if install && self.shown_as.is_none() {
            if let Some(r) = found.clone() {
                self.start_install(&ctx, r, pack);
            }
        }
        if skip {
            if let Some(r) = &found {
                if self.shown_as.is_none() {
                    let _ = write_setting(SKIP, &r.version);
                }
                event = Some(Event::Toast(trf("Skrinchik {} will not be offered at start", &[&r.version])));
            }
            close = true;
        }
        if close {
            self.open = false;
            self.error = None;
            // a finished or failed installation is forgotten; one in progress goes on
            if !busy {
                self.install = None;
            }
        }
        if restart && self.shown_as.is_none() {
            return Some(Event::Restart);
        }
        if quit { Some(Event::Quit) } else { event }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_once_a_day_by_itself() {
        let day = update::EVERY_SECS;
        assert!(due(1_000_000, None));
        assert!(!due(1_000_000, Some(1_000_000 - 10)));
        assert!(!due(1_000_000, Some(1_000_000 - day + 1)));
        assert!(due(1_000_000, Some(1_000_000 - day)));
        // the clock was set back: the last look is in the future
        assert!(due(1_000_000, Some(1_000_500)));
    }

    #[test]
    fn the_menu_offers_the_newer_version() {
        let mut s = State::default();
        assert_eq!(s.menu_label(), "Check for Updates…");
        // the same version, or an older release than this build, is nothing to offer
        s.latest = Some(Release { version: VERSION.into(), ..Default::default() });
        assert!(s.found().is_none());
        s.latest = Some(Release { version: "0.0.1".into(), ..Default::default() });
        assert_eq!(s.menu_label(), "Check for Updates…");
        s.latest = Some(Release { version: "99.0.0".into(), ..Default::default() });
        assert_eq!(s.menu_label(), "Update to 99.0.0…");
        // a run that takes a picture, or a test, asks nothing and writes nothing
        let ctx = egui::Context::default();
        let mut quiet = State::default();
        assert_eq!(quiet.tick(&ctx, true, true), None);
        assert!(quiet.wait.is_none() && !quiet.looked && !quiet.msi_told);
    }
}
