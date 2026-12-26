//! Recording the screen, as the user sees it: the question about the video codec before
//! the first recording, with its download and Cisco's licence for it; on Windows and macOS, the
//! screens and windows to choose what is recorded from, as the system's own dialog shows
//! them on Linux, where the system asks that itself; the notice that a recording is going
//! on, with the button that ends it; and what became of the recording. The sound that goes
//! into a recording is set in the preferences.

use crate::codec;
use crate::i18n::{tr, trf};
use crate::models::{DownloadError, Progress, human_size};
use crate::preferences::{frame, header, shade};
use crate::record::{self, Outcome, Phase};
use crate::screen::What;
use crate::sound;
use crate::widgets::*;
use egui::{Align2, Color32, CornerRadius, Id, Rect, RichText, Ui, pos2, vec2};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};

/// Whether this system's version of the program records the screen.
pub const AVAILABLE: bool = true;

const RED: Color32 = Color32::from_rgb(0xe5, 0x48, 0x4d);
const WARN: Color32 = Color32::from_rgb(0xf0, 0x6a, 0x6a);

#[derive(Default)]
pub struct State {
    view: View,
    recording: Option<record::Recording>,
    /// The file to record into once the codec is downloaded; `None` when the codec was
    /// asked for in the preferences, with nothing to record yet.
    pending: Option<PathBuf>,
    /// The window was asked to get out of the way of this recording.
    out_of_the_way: bool,
    /// A recording that only shows itself, for a picture of the window: what it is doing,
    /// how long and how large it is, and what it has to say about its sound.
    shown: Option<(Phase, u64, u64, Option<String>)>,
}

#[derive(Default)]
enum View {
    #[default]
    Nothing,
    /// Whether to download the codec.
    Ask,
    Downloading(Arc<Progress>, Receiver<Result<(), DownloadError>>),
    DownloadFailed(String),
    /// What to record into a file: a screen or a window.
    #[cfg(any(windows, target_os = "macos"))]
    Choose(Box<Choosing>),
    /// Cisco's licence; `true` when it was opened from the question, to go back to it.
    License(bool),
    Failed(String),
}

/// The question what to record (Windows and macOS): the screens and the windows there are to choose
/// from, in two lists of which one is shown at a time, as the system's own dialog has them on
/// Linux.
#[cfg(any(windows, target_os = "macos"))]
struct Choosing {
    /// The file to record into.
    path: PathBuf,
    screens: Vec<crate::system_screens::Choice>,
    windows: Vec<crate::system_screens::Choice>,
    /// The screens are shown, not the windows.
    on_screens: bool,
    chosen: Option<What>,
    /// The small pictures of the screens and the icons of the windows, as a thread of their
    /// own makes them; and those that came, ready to be drawn.
    looks: Option<Receiver<(What, egui::ColorImage)>>,
    seen: Vec<(What, egui::TextureHandle)>,
    /// What the recording will hear, as the preferences say.
    sound: sound::Choice,
}

#[cfg(any(windows, target_os = "macos"))]
impl Choosing {
    fn new(path: PathBuf, screens: Vec<crate::system_screens::Choice>, windows: Vec<crate::system_screens::Choice>) -> Choosing {
        // the main screen is chosen to begin with: Record records it
        let chosen = screens.first().map(|s| s.what);
        Choosing { path, screens, windows, on_screens: true, chosen, looks: None, seen: Vec::new(), sound: sound::Choice::load() }
    }

    /// Starts making the looks of what there is to choose from: the icons first, which take
    /// no time, then the pictures of the screens.
    fn look_for(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let wanted: Vec<What> = self.windows.iter().chain(&self.screens).map(|c| c.what).collect();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for what in wanted {
                let look = match what {
                    What::Window(_) => crate::system_screens::icon(what),
                    _ => crate::system_screens::screen_picture(what, 480),
                };
                let Some(look) = look else { continue };
                let image = egui::ColorImage::from_rgba_unmultiplied([look.width() as usize, look.height() as usize], look.as_raw());
                // the question was closed
                if tx.send((what, image)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        self.looks = Some(rx);
    }

    /// Takes in the looks that came.
    fn take_looks(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.looks else { return };
        for (what, image) in rx.try_iter() {
            let texture = ctx.load_texture(format!("record-look-{what:?}"), image, egui::TextureOptions::LINEAR);
            self.seen.push((what, texture));
        }
    }

    fn look(&self, what: What) -> Option<&egui::TextureHandle> {
        self.seen.iter().find(|(w, _)| *w == what).map(|(_, t)| t)
    }

    /// Shows the screens (`on`) or the windows: what was chosen in the list that is shown
    /// stays chosen, else the first of it is.
    fn show(&mut self, on: bool) {
        self.on_screens = on;
        let list = if on { &self.screens } else { &self.windows };
        if !list.iter().any(|c| Some(c.what) == self.chosen) {
            self.chosen = list.first().map(|c| c.what);
        }
    }
}

/// What the recording asks of the program.
pub enum Event {
    /// The recording is to be opened and watched.
    Play(PathBuf),
    /// A recording has been made and is in this file.
    Made(PathBuf),
    Toast(String),
    /// The recording has started: the window gets out of the picture.
    StepAside,
    /// The recording is over: the window comes back, where the system lets it.
    ComeBack,
}

/// `1:05`, or `1:02:03` from an hour on.
pub fn clock(millis: u64) -> String {
    let s = millis / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The folder recordings go to: the user's folder for videos as Windows knows it, wherever
/// the user has moved it, or the home folder when there is none.
#[cfg(windows)]
pub fn videos_dir() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Videos, SHGetKnownFolderPath};
    let mut text: *mut u16 = std::ptr::null_mut();
    let got = unsafe { SHGetKnownFolderPath(&FOLDERID_Videos, 0, std::ptr::null_mut(), &mut text) };
    let known = (got >= 0 && !text.is_null()).then(|| {
        let len = (0..).take_while(|i| unsafe { *text.add(*i) } != 0).count();
        PathBuf::from(std::ffi::OsString::from_wide(unsafe { std::slice::from_raw_parts(text, len) }))
    });
    // the system asks for the memory back whether it gave a folder or not
    unsafe { CoTaskMemFree(text as *const _) };
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).filter(|p| p.is_absolute());
    known.filter(|d| d.is_absolute() && d.is_dir()).or(home)
}

/// The folder recordings go to: the user's folder for videos as the system names it, or the
/// home folder when there is none.
#[cfg(target_os = "linux")]
pub fn videos_dir() -> Option<PathBuf> {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let home = env("HOME").map(PathBuf::from).filter(|p| p.is_absolute())?;
    let config = env("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".config"));
    let named = std::fs::read_to_string(config.join("user-dirs.dirs")).ok().and_then(|text| videos_dir_in(&text, &home));
    named.into_iter().chain([home.join("Videos")]).find(|d| d.is_dir()).or(Some(home))
}

/// The folder for videos in the text of `user-dirs.dirs`: `XDG_VIDEOS_DIR="$HOME/Videos"`.
#[cfg(target_os = "linux")]
fn videos_dir_in(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text.lines().filter_map(|l| l.trim().strip_prefix("XDG_VIDEOS_DIR=")).next_back()?;
    let value = value.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    // the system writes the home folder itself here when the user has no folder for videos
    (path.is_absolute() && path != home).then_some(path)
}

/// The folder recordings go to: Movies, as macOS has it for every user, or the home folder.
#[cfg(target_os = "macos")]
pub fn videos_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute())?;
    Some(home.join("Movies")).filter(|d| d.is_dir()).or(Some(home))
}

/// A file for a recording named `name` in `dir` that is not there yet.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let mut path = dir.join(format!("{name}.mp4"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{name} ({n}).mp4"));
        n += 1;
    }
    path
}

impl State {
    /// A recording is being started, made or saved.
    pub fn active(&self) -> bool {
        self.recording.is_some()
    }

    /// The screen is being recorded: shared and not yet being saved.
    pub fn recording_now(&self) -> bool {
        self.recording.as_ref().is_some_and(|r| matches!(r.status.phase(), Phase::Settling | Phase::Recording))
    }

    /// Stops the recording that goes on, as the Stop button does. False when there is none.
    pub fn stop(&mut self) -> bool {
        match &self.recording {
            Some(r) if self.recording_now() => {
                r.stop();
                true
            }
            _ => false,
        }
    }

    /// One of the windows of the recording is shown.
    pub fn open(&self) -> bool {
        self.active() || self.shown.is_some() || !matches!(self.view, View::Nothing)
    }

    /// Something is going on that a picture of the window waits for.
    pub fn busy(&self) -> bool {
        self.active() || matches!(self.view, View::Downloading(..))
    }

    /// Starts a recording into a new file named `name` in `dir`, which is made if it is not
    /// there (the folder of its project in the history), or in the folder for videos when
    /// none is given, after asking for the codec if it is not there yet.
    pub fn start(&mut self, ctx: &egui::Context, name: &str, dir: Option<&Path>) -> Option<Event> {
        if self.open() {
            return None;
        }
        if !codec::available() {
            return Some(Event::Toast(tr("There is no video codec for this kind of computer, so the screen cannot be recorded").into()));
        }
        let Some(dir) = dir.map(Path::to_path_buf).or_else(videos_dir) else { return Some(Event::Toast(tr("There is no folder to save the recording in").into())) };
        let path = free_path(&dir, name);
        if codec::installed() {
            self.begin(ctx, path);
        } else {
            self.pending = Some(path);
            self.view = View::Ask;
        }
        None
    }

    /// The codec is there: on Linux the recording starts, and the system asks what to
    /// share; on Windows and macOS the user is asked here what to record.
    fn begin(&mut self, ctx: &egui::Context, path: PathBuf) {
        // the sound is as the preferences say at this moment
        #[cfg(target_os = "linux")]
        self.launch(ctx, path, What::Asked, sound::Choice::load());
        #[cfg(any(windows, target_os = "macos"))]
        {
            let screens = crate::system_screens::screens();
            // a check without a desktop records stripes: there is nothing to choose
            match (std::env::var_os("SKRINCHIK_FAKE_CAPTURE").is_some(), screens.first()) {
                (true, screen) => self.launch(ctx, path, screen.map_or(What::Screen(0), |s| s.what), sound::Choice::load()),
                (_, None) => self.view = View::Failed(tr("There is no screen to record").into()),
                #[cfg(windows)]
                _ if !crate::system_screens::supported() => self.view = View::Failed(tr("This version of Windows cannot record the screen: it takes Windows 10 of May 2019 or later").into()),
                #[cfg(target_os = "macos")]
                _ if crate::system_screens::refused().is_some() => self.view = View::Failed(crate::system_screens::refused().unwrap_or_default()),
                _ => {
                    let mut choosing = Choosing::new(path, screens, crate::system_screens::windows());
                    choosing.look_for(ctx);
                    self.view = View::Choose(Box::new(choosing));
                }
            }
        }
    }

    /// Starts recording `what` into `path`, with the sound of `sound`.
    fn launch(&mut self, ctx: &egui::Context, path: PathBuf, what: What, sound: sound::Choice) {
        self.view = View::Nothing;
        self.out_of_the_way = false;
        // the folder of a new project is made for its recording; if it cannot be, the
        // recording says so itself when it finds no place for its file
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let ctx = ctx.clone();
        self.recording = Some(record::start(path, what, sound, move || ctx.request_repaint()));
    }

    /// Opens the question about the codec with nothing to record after it (from the preferences).
    pub fn ask_for_codec(&mut self) {
        if !self.open() {
            self.pending = None;
            self.view = View::Ask;
        }
    }

    pub fn show_license(&mut self) {
        if !self.open() {
            self.view = View::License(false);
        }
    }

    fn download(&mut self, ctx: &egui::Context) {
        let progress = Arc::new(Progress::default());
        let (tx, rx) = mpsc::channel();
        let (p, ctx) = (progress.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(codec::download(&p));
            ctx.request_repaint();
        });
        self.view = View::Downloading(progress, rx);
    }

    /// Ends a recording that is going on and waits until its file is in order: the program
    /// is closing.
    pub fn finish_now(&mut self) {
        if let Some(rec) = self.recording.take() {
            rec.stop();
            // while the system still asks what to share there is no file to wait for
            if rec.status.phase() != Phase::Starting {
                let _ = rec.done.recv_timeout(std::time::Duration::from_secs(30));
            }
        }
    }

    /// Takes in what the threads have finished. Runs also while the window is not shown.
    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<Event> {
        let mut events = Vec::new();
        if let View::Downloading(_, rx) = &self.view {
            match rx.try_recv() {
                Ok(Ok(())) => match self.pending.take() {
                    Some(path) => self.begin(ctx, path),
                    None => {
                        self.view = View::Nothing;
                        events.push(Event::Toast(tr("The video codec is installed").into()));
                    }
                },
                Ok(Err(DownloadError::Cancelled)) => self.view = View::Ask,
                Ok(Err(e)) => self.view = View::DownloadFailed(e.message()),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.view = View::DownloadFailed(DownloadError::Network(String::new()).message()),
            }
        }
        let Some(rec) = &self.recording else { return events };
        // as soon as the screen is shared, before the first picture is taken
        if !self.out_of_the_way && rec.status.phase() != Phase::Starting {
            self.out_of_the_way = true;
            events.push(Event::StepAside);
        }
        let outcome = match rec.done.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => return events,
            Err(mpsc::TryRecvError::Disconnected) => Outcome::Failed(tr("The recording stopped unexpectedly").into()),
        };
        self.recording = None;
        self.view = match outcome {
            // the recording is opened at once, as a screenshot is, to be looked at and
            // worked on; if it came out short of what was recorded, that is said beside it
            Outcome::Saved { path, problem, .. } => {
                events.push(Event::Made(path.clone()));
                events.push(Event::Play(path));
                events.extend(problem.map(Event::Toast));
                View::Nothing
            }
            Outcome::Cancelled => View::Nothing,
            Outcome::Failed(why) => View::Failed(why),
        };
        events.push(Event::ComeBack);
        events
    }

    /// A state for a picture of the window: nothing is downloaded or recorded.
    pub fn show_as(&mut self, what: &str) {
        let sample = || PathBuf::from("/home/user/Videos").join(format!("{}.mp4", trf("Recording {}", &[&"14-05-33"])));
        match what {
            "ask" => {
                self.pending = Some(sample());
                self.view = View::Ask;
            }
            "ask-prefs" => self.view = View::Ask,
            "download-failed" => self.view = View::DownloadFailed(DownloadError::Network(String::new()).message()),
            "license" => self.view = View::License(false),
            // the screens, two of them with pictures of what they show; or the windows
            #[cfg(any(windows, target_os = "macos"))]
            "choose" | "choose-windows" => {
                let window = |n: isize, title: &str, size| crate::system_screens::Choice { what: What::Window(n), title: title.into(), size, main: false };
                let screen = |n: isize, size, main| crate::system_screens::Choice { what: What::Screen(n), title: String::new(), size, main };
                let mut choosing = Choosing::new(sample(), vec![screen(1, [2560, 1440], true), screen(2, [1920, 1080], false)], vec![window(1, "Quarterly report.xlsx - Excel", [1600, 900]), window(2, "Inbox - Mail", [1280, 800]), window(3, "Documents", [1100, 700])]);
                choosing.sound = sound::Choice { system: true, microphone: true, device: None };
                let (tx, rx) = mpsc::channel();
                for (n, picture) in [(1, crate::sample::sample_image()), (2, crate::sample::bg_preset(3))] {
                    let small = image::imageops::thumbnail(&picture, 480, 270);
                    let _ = tx.send((What::Screen(n), egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw())));
                }
                choosing.looks = Some(rx);
                if what == "choose-windows" {
                    choosing.show(false);
                    choosing.chosen = Some(What::Window(2));
                }
                self.view = View::Choose(Box::new(choosing));
            }
            "starting" => self.shown = Some((Phase::Starting, 0, 0, None)),
            "going" => self.shown = Some((Phase::Recording, 83_000, 4_600_000, None)),
            "going-unheard" => self.shown = Some((Phase::Recording, 83_000, 4_600_000, Some(trf("The microphone is not recorded: {}", &[&"the device did not answer"])))),
            "saving" => self.shown = Some((Phase::Saving, 83_000, 4_600_000, None)),
            "failed" => self.view = View::Failed(trf("The system didn't share the screen: {}", &[&"org.freedesktop.portal.Desktop: no such interface"])),
            _ => {}
        }
    }

    /// Draws what there is to show. A recording that is going on covers the window.
    pub fn ui(&mut self, ui: &mut Ui, full: Rect) -> Option<Event> {
        let ctx = ui.ctx().clone();
        let going = self.recording.as_ref().map(|r| (r.status.phase(), r.status.millis.load(Ordering::Relaxed), r.status.bytes.load(Ordering::Relaxed), r.status.note())).or_else(|| self.shown.clone());
        if let Some((phase, millis, bytes, note)) = going {
            if self.going_ui(&ctx, full, phase, millis, bytes, note.as_deref()) {
                if let Some(r) = &self.recording {
                    r.stop();
                }
            }
            // the clock of the recording goes on
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return None;
        }
        if matches!(self.view, View::Nothing) {
            return None;
        }
        shade(&ctx, "record-shade", full);
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        #[cfg(any(windows, target_os = "macos"))]
        let choosing = matches!(self.view, View::Choose(_));
        #[cfg(target_os = "linux")]
        let choosing = false;
        let w = (full.width() - 40.0).min(if choosing { 600.0 } else { 520.0 });
        let mut next: Option<View> = None;
        let mut download = false;
        // what was clicked on to be recorded, the list to show, and whether to record now:
        // set only where what is recorded is chosen here
        #[cfg_attr(target_os = "linux", allow(unused_mut))]
        let (mut picked, mut tab, mut go): (Option<What>, Option<bool>, bool) = (None, None, false);
        #[cfg(any(windows, target_os = "macos"))]
        if let View::Choose(c) = &mut self.view {
            c.take_looks(&ctx);
            go = c.chosen.is_some() && ctx.input(|i| i.key_pressed(egui::Key::Enter));
        }
        egui::Area::new(Id::new("record")).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(&ctx, |ui| {
            frame().show(ui, |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                ui.spacing_mut().button_padding = vec2(16.0, 7.0);
                let say = |ui: &mut Ui, text: &str, size: f32, color: Color32| {
                    ui.add(egui::Label::new(RichText::new(text).font(regular(size)).color(color)).wrap());
                };
                let button = |ui: &mut Ui, label: &str, primary: bool| {
                    ui.add(egui::Button::new(RichText::new(label).font(bold(14.0)).color(TEXT)).fill(if primary { ACCENT } else { BTN }).corner_radius(CornerRadius::same(16)).min_size(vec2(0.0, 34.0))).clicked()
                };
                match &self.view {
                    View::Nothing => {}
                    View::Ask | View::DownloadFailed(_) => {
                        let mut close = header(ui, tr("Video Codec for Recordings")) || esc;
                        say(ui, &trf("To record the screen and to play recordings, Skrinchik needs the H.264 video codec. It is not part of the program: it is downloaded from Cisco ({}) and kept on this computer. You can remove it again in Preferences.", &[&human_size(codec::download_size())]), 14.0, TEXT);
                        ui.add_space(4.0);
                        // the words Cisco's licence asks for, as they are
                        say(ui, codec::NOTICE, 13.0, DIM);
                        if let View::DownloadFailed(why) = &self.view {
                            ui.add_space(4.0);
                            say(ui, why, 13.5, WARN);
                        }
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            let label = match (&self.view, self.pending.is_some()) {
                                (View::DownloadFailed(_), _) => tr("Try Again"),
                                (_, true) => tr("Download and Record"),
                                (_, false) => tr("Download"),
                            };
                            download = button(ui, label, true);
                            if button(ui, tr("Licence…"), false) {
                                next = Some(View::License(true));
                            }
                            close |= button(ui, tr("Cancel"), false);
                        });
                        if close {
                            next = Some(View::Nothing);
                        }
                    }
                    View::Downloading(progress, _) => {
                        if header(ui, tr("Video Codec for Recordings")) || esc {
                            progress.cancel.store(true, Ordering::Relaxed);
                        }
                        let (done, size) = (progress.done.load(Ordering::Relaxed), codec::download_size().max(1));
                        say(ui, &trf("Downloading the codec from Cisco: {} of {}", &[&human_size(done), &human_size(size)]), 14.0, TEXT);
                        ui.add_space(6.0);
                        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), egui::Sense::hover());
                        ui.painter().rect_filled(bar, CornerRadius::same(3), SWITCH_OFF);
                        let part = Rect::from_min_size(bar.min, vec2(bar.width() * (done as f32 / size as f32).clamp(0.0, 1.0), bar.height()));
                        ui.painter().rect_filled(part, CornerRadius::same(3), ACCENT);
                        ui.add_space(12.0);
                        if button(ui, tr("Cancel"), false) {
                            progress.cancel.store(true, Ordering::Relaxed);
                        }
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    #[cfg(any(windows, target_os = "macos"))]
                    View::Choose(c) => {
                        let mut close = header(ui, tr("Choose what to record")) || esc;
                        say(ui, tr("When the recording starts, this window gets out of the way."), 13.0, DIM);
                        ui.add_space(8.0);
                        tab = tabs(ui, c.on_screens).filter(|on| *on != c.on_screens);
                        ui.add_space(10.0);
                        // the lists keep one height, as the system's dialog does
                        let body = (full.height() - 290.0).clamp(150.0, 330.0);
                        egui::ScrollArea::vertical().id_salt(("record-what", c.on_screens)).max_height(body).min_scrolled_height(body).auto_shrink([false, false]).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            // room for the frame around a chosen screen
                            ui.add_space(4.0);
                            if c.on_screens {
                                let (n, gap) = (c.screens.len(), 14.0);
                                let columns = if n <= 1 { 1 } else if n <= 4 { 2 } else { 3 };
                                let wide = ((ui.available_width() - gap * (columns - 1) as f32) / columns as f32).min(260.0);
                                for (row, line) in c.screens.chunks(columns).enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        // a row with fewer screens stands in the middle
                                        ui.add_space(((ui.available_width() - line.len() as f32 * (wide + gap) + gap) / 2.0).max(0.0));
                                        for (k, screen) in line.iter().enumerate() {
                                            let n = row * columns + k;
                                            let name = trf("Screen {}", &[&(n + 1)]);
                                            let size = format!("{} × {}", screen.size[0], screen.size[1]);
                                            let about = if screen.main && c.screens.len() > 1 { format!("{} · {size}", tr("Main screen")) } else { size };
                                            let resp = screen_tile(ui, ("record-screen", n), wide, &name, &about, c.look(screen.what), c.chosen == Some(screen.what));
                                            if resp.clicked() {
                                                picked = Some(screen.what);
                                            }
                                            go |= resp.double_clicked();
                                        }
                                    });
                                    ui.add_space(gap);
                                }
                            } else {
                                if c.windows.is_empty() {
                                    ui.add_space(20.0);
                                    say(ui, tr("No other windows are open"), 13.5, DIM);
                                }
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for (n, window) in c.windows.iter().enumerate() {
                                    let resp = window_row(ui, ("record-window", n), &window.title, window.size, c.look(window.what), c.chosen == Some(window.what));
                                    if resp.clicked() {
                                        picked = Some(window.what);
                                    }
                                    go |= resp.double_clicked();
                                }
                            }
                        });
                        ui.add_space(8.0);
                        // what is heard is set in the preferences, and said here
                        let heard = match (c.sound.system, c.sound.microphone) {
                            (true, true) => tr("With the sound of the computer and the microphone"),
                            (true, false) => tr("With the sound of the computer"),
                            (false, true) => tr("With the microphone"),
                            (false, false) => tr("Without sound"),
                        };
                        let glyph = if c.sound.any() { egui_phosphor::regular::SPEAKER_HIGH } else { egui_phosphor::regular::SPEAKER_SLASH };
                        let mut job = egui::text::LayoutJob::default();
                        job.append(&format!("{glyph}  "), 0.0, egui::TextFormat { font_id: icon_font(14.0), color: DIM, valign: egui::Align::Center, ..Default::default() });
                        job.append(&format!("{heard} · {}", tr("set in Preferences")), 0.0, egui::TextFormat { font_id: regular(12.5), color: DIM, valign: egui::Align::Center, ..Default::default() });
                        job.halign = egui::Align::Center;
                        ui.vertical_centered(|ui| ui.add(egui::Label::new(job).wrap()));
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add_enabled_ui(c.chosen.is_some(), |ui| {
                                    go |= button(ui, tr("Record"), true);
                                });
                                close |= button(ui, tr("Cancel"), false);
                            });
                        });
                        if close {
                            next = Some(View::Nothing);
                        }
                    }
                    View::License(back) => {
                        let close = header(ui, tr("Licence of the Video Codec")) || esc;
                        egui::ScrollArea::vertical().max_height((full.height() - 190.0).clamp(140.0, 420.0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            // Cisco's own words, which its licence asks to be shown as they are
                            say(ui, codec::LICENSE.trim(), 12.5, TEXT);
                        });
                        ui.add_space(10.0);
                        if button(ui, if *back { tr("Back") } else { tr("Close") }, false) || close {
                            next = Some(if *back { View::Ask } else { View::Nothing });
                        }
                    }
                    View::Failed(why) => {
                        let mut close = header(ui, tr("The Screen Was Not Recorded")) || esc;
                        say(ui, why, 14.0, TEXT);
                        ui.add_space(12.0);
                        close |= button(ui, tr("Close"), false);
                        if close {
                            next = Some(View::Nothing);
                        }
                    }
                }
            });
        });
        #[cfg(any(windows, target_os = "macos"))]
        if let View::Choose(c) = &mut self.view {
            if let Some(on) = tab {
                c.show(on);
            }
            if let Some(what) = picked {
                c.chosen = Some(what);
            }
        }
        #[cfg(target_os = "linux")]
        let _ = (picked, tab);
        if go {
            #[cfg(any(windows, target_os = "macos"))]
            if let View::Choose(c) = std::mem::take(&mut self.view) {
                match c.chosen {
                    // the sound is as the preferences say at this moment
                    Some(what) => self.launch(&ctx, c.path, what, sound::Choice::load()),
                    None => self.view = View::Choose(c),
                }
            }
        } else if download {
            self.download(&ctx);
        } else if let Some(v) = next {
            if matches!(v, View::Nothing) {
                self.pending = None;
            }
            self.view = v;
        }
        // nothing is asked of the program from these windows: what a recording that was made
        // asks for comes from `poll`
        None
    }

    /// The notice over the whole window while a recording goes on, with `note` when there
    /// is something to say about its sound; true when Stop is pressed.
    fn going_ui(&self, ctx: &egui::Context, full: Rect, phase: Phase, millis: u64, bytes: u64, note: Option<&str>) -> bool {
        shade(ctx, "record-shade", full);
        // a sound that is not recorded is said under the rest, while the screen is recorded
        let note = note.filter(|_| matches!(phase, Phase::Settling | Phase::Recording));
        let more = if note.is_some() { 44.0 } else { 0.0 };
        let size = vec2((full.width() - 40.0).min(480.0), 250.0 + more);
        let rect = Rect::from_center_size(full.center(), size);
        let mut stop = false;
        egui::Area::new(Id::new("record-going")).order(egui::Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(size, egui::Sense::click());
            let p = ui.painter().clone();
            p.rect_filled(r, CornerRadius::same(14), Color32::from_rgb(0x24, 0x24, 0x28));
            p.rect_stroke(r, CornerRadius::same(14), egui::Stroke::new(1.0, Color32::from_rgb(0x44, 0x44, 0x48)), egui::StrokeKind::Inside);
            let cx = r.center().x;
            // long texts are wrapped to the width of the notice
            let lines = |text: &str, y: f32, font: egui::FontId, color: Color32| {
                let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, r.width() - 48.0);
                job.halign = egui::Align::Center;
                let galley = p.layout_job(job);
                // a centred text is placed by its middle
                p.galley(pos2(cx, y - galley.size().y / 2.0), galley, color);
            };
            match phase {
                // except on Linux what is recorded was chosen before this: the recording is on its way
                Phase::Starting if cfg!(not(target_os = "linux")) => {
                    egui::Spinner::new().size(34.0).color(TEXT).paint_at(ui, Rect::from_center_size(pos2(cx, r.top() + 92.0), vec2(34.0, 34.0)));
                    lines(tr("Starting the recording…"), r.top() + 150.0, bold(16.0), TEXT);
                }
                Phase::Starting => {
                    egui::Spinner::new().size(34.0).color(TEXT).paint_at(ui, Rect::from_center_size(pos2(cx, r.top() + 62.0), vec2(34.0, 34.0)));
                    lines(tr("Choose what to record"), r.top() + 118.0, bold(16.0), TEXT);
                    lines(tr("The system asks which screen or window to share. When the recording starts, this window gets out of the way."), r.top() + 170.0, regular(13.0), DIM);
                }
                Phase::Settling | Phase::Recording => {
                    let time = clock(millis);
                    let galley = p.layout_no_wrap(time, bold(56.0), TEXT);
                    let left = cx - (galley.size().x + 34.0) / 2.0;
                    // the red light blinks once a second
                    let lit = ctx.input(|i| i.time).fract() < 0.6;
                    p.circle_filled(pos2(left + 10.0, r.top() + 60.0), 10.0, if lit { RED } else { Color32::from_rgb(0x6a, 0x2c, 0x2f) });
                    p.galley(pos2(left + 34.0, r.top() + 60.0 - galley.size().y / 2.0), galley, TEXT);
                    lines(&trf("The screen is being recorded  ·  {}", &[&human_size(bytes)]), r.top() + 114.0, bold(15.0), TEXT);
                    let how = if cfg!(not(target_os = "linux")) { tr("To finish, open this window again and press Stop.") } else { tr("To finish, press Stop here or stop sharing the screen in the system's panel.") };
                    lines(how, r.top() + 150.0, regular(13.0), DIM);
                    if let Some(note) = note {
                        lines(note, r.top() + 190.0, regular(13.0), WARN);
                    }
                    let b = Rect::from_center_size(pos2(cx, r.top() + 208.0 + more), vec2(150.0, 38.0));
                    stop = pill_button(ui, b, Id::new("record-stop"), tr("Stop"), Some(egui_phosphor::regular::STOP), RED, Color32::from_rgb(0xf0, 0x5d, 0x62), 19.0).clicked();
                }
                Phase::Saving => {
                    egui::Spinner::new().size(34.0).color(TEXT).paint_at(ui, Rect::from_center_size(pos2(cx, r.top() + 92.0), vec2(34.0, 34.0)));
                    lines(tr("Saving the recording…"), r.top() + 150.0, bold(16.0), TEXT);
                }
            }
        });
        stop
    }
}

/// The two lists to choose what to record from, as tabs: the windows and the screens.
/// Gives the one that is clicked on: true for the screens.
#[cfg(any(windows, target_os = "macos"))]
fn tabs(ui: &mut Ui, on_screens: bool) -> Option<bool> {
    use egui_phosphor::regular as ic;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), egui::Sense::hover());
    let (wide, gap) = (200.0, 8.0);
    let mut clicked = None;
    for (n, (glyph, name, screens)) in [(ic::APP_WINDOW, tr("Application Window"), false), (ic::MONITOR, tr("Entire Screen"), true)].into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(row.center().x - wide - gap / 2.0 + n as f32 * (wide + gap), row.top()), vec2(wide, row.height()));
        let resp = ui.interact(r, Id::new(("record-tab", n)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let on = screens == on_screens;
        let p = ui.painter();
        if on {
            p.rect_filled(r, CornerRadius::same(8), BTN);
            p.rect_stroke(r, CornerRadius::same(8), egui::Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
        } else if resp.hovered() {
            p.rect_filled(r, CornerRadius::same(8), Color32::from_white_alpha(10));
        }
        let words = p.layout_no_wrap(name.to_string(), bold(14.0), TEXT);
        let left = r.center().x - (words.size().x + 24.0) / 2.0;
        p.text(pos2(left + 8.0, r.center().y), Align2::CENTER_CENTER, glyph, icon_font(16.0), TEXT);
        p.galley(pos2(left + 24.0, r.center().y - words.size().y / 2.0), words, TEXT);
        if resp.clicked() {
            clicked = Some(screens);
        }
    }
    clicked
}

/// A screen to choose: a small picture of what it shows (a sign of a screen until the
/// picture is made), its name under it and a word about it. A chosen one is framed.
#[cfg(any(windows, target_os = "macos"))]
fn screen_tile(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, wide: f32, name: &str, about: &str, look: Option<&egui::TextureHandle>, chosen: bool) -> egui::Response {
    let high = wide * 9.0 / 16.0;
    let (r, _) = ui.allocate_exact_size(vec2(wide, high + 48.0), egui::Sense::hover());
    let resp = ui.interact(r, Id::new(id), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let frame = Rect::from_min_size(r.min, vec2(wide, high));
    p.rect_filled(frame, CornerRadius::same(8), Color32::from_rgb(0x1a, 0x1a, 0x1d));
    match look {
        Some(t) => {
            // as large as it fits, and as wide for its height as the screen is
            let [w, h] = t.resolution().map(|v| v.max(1) as f32);
            let by = ((frame.width() - 8.0) / w).min((frame.height() - 8.0) / h);
            let shown = Rect::from_center_size(frame.center(), vec2(w * by, h * by));
            p.image(t.id(), shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => icon(ui, frame.center(), egui_phosphor::regular::MONITOR, 34.0, DIM),
    }
    if chosen {
        p.rect_stroke(frame.expand(2.0), CornerRadius::same(10), egui::Stroke::new(2.5, ACCENT), egui::StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_stroke(frame.expand(1.0), CornerRadius::same(9), egui::Stroke::new(1.0, BTN_SEL), egui::StrokeKind::Inside);
    }
    p.text(pos2(r.center().x, frame.bottom() + 15.0), Align2::CENTER_CENTER, name, bold(13.5), TEXT);
    p.text(pos2(r.center().x, frame.bottom() + 34.0), Align2::CENTER_CENTER, about, regular(12.0), DIM);
    resp
}

/// A window to choose, as a row: its icon (a sign of a window when it has none), its title
/// and its size at the right. A chosen one stands out.
#[cfg(any(windows, target_os = "macos"))]
fn window_row(ui: &mut Ui, id: impl std::hash::Hash, title: &str, size: [u32; 2], look: Option<&egui::TextureHandle>, chosen: bool) -> egui::Response {
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let _ = id;
    let p = ui.painter().with_clip_rect(row);
    if chosen {
        p.rect_filled(row, CornerRadius::same(10), Color32::from_rgb(0x24, 0x3d, 0x5e));
        p.rect_stroke(row, CornerRadius::same(10), egui::Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_filled(row, CornerRadius::same(10), BTN);
    }
    let sign = pos2(row.left() + 24.0, row.center().y);
    match look {
        Some(t) => {
            p.image(t.id(), Rect::from_center_size(sign, vec2(24.0, 24.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => icon(ui, sign, egui_phosphor::regular::APP_WINDOW, 20.0, TEXT),
    }
    let size = p.layout_no_wrap(format!("{} × {}", size[0], size[1]), regular(12.5), DIM);
    let size_at = pos2(row.right() - 14.0 - size.size().x, row.center().y - size.size().y / 2.0);
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_string(), regular(14.0), TEXT);
    job.wrap = egui::text::TextWrapping { max_width: (size_at.x - row.left() - 48.0 - 16.0).max(0.0), max_rows: 1, break_anywhere: true, ..Default::default() };
    let title = p.layout_job(job);
    p.galley(pos2(row.left() + 48.0, row.center().y - title.size().y / 2.0), title, TEXT);
    p.galley(size_at, size, DIM);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_of_a_recording_is_shown_as_a_clock() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(59_999), "0:59");
        assert_eq!(clock(83_000), "1:23");
        assert_eq!(clock(3_723_000), "1:02:03");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_folder_for_videos_is_read_from_the_systems_list() {
        let home = Path::new("/home/ann");
        let text = "# comment\nXDG_PICTURES_DIR=\"$HOME/Pictures\"\nXDG_VIDEOS_DIR=\"$HOME/Видео\"\n";
        assert_eq!(videos_dir_in(text, home), Some(PathBuf::from("/home/ann/Видео")));
        assert_eq!(videos_dir_in("XDG_VIDEOS_DIR=\"/data/video\"", home), Some(PathBuf::from("/data/video")));
        // no folder for videos: the system writes the home folder itself
        assert_eq!(videos_dir_in("XDG_VIDEOS_DIR=\"$HOME/\"", home), None);
        assert_eq!(videos_dir_in("XDG_VIDEOS_DIR=\"relative\"", home), None);
        assert_eq!(videos_dir_in("XDG_MUSIC_DIR=\"$HOME/Music\"", home), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_has_a_folder_for_recordings() {
        let dir = videos_dir().expect("a folder");
        assert!(dir.is_absolute() && dir.is_dir(), "{dir:?}");
    }

    #[test]
    fn a_recording_never_takes_the_name_of_a_file_that_is_there() {
        let dir = std::env::temp_dir().join(format!("skrinchik-record-view-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_path(&dir, "Recording"), dir.join("Recording.mp4"));
        std::fs::write(dir.join("Recording.mp4"), b"").unwrap();
        assert_eq!(free_path(&dir, "Recording"), dir.join("Recording (2).mp4"));
        std::fs::write(dir.join("Recording (2).mp4"), b"").unwrap();
        assert_eq!(free_path(&dir, "Recording"), dir.join("Recording (3).mp4"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
