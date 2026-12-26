use crate::i18n::{self, tr, trf};
use crate::render::*;
use crate::widgets::*;
use crate::{APP_NAME, background, capture, cover, history, models, ocr, picker, preferences, sample, snippet};
use egui::{Align2, Color32, CornerRadius, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};
use egui_phosphor::regular as ic;
use image::RgbaImage;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

/// The key of the history, with Ctrl or Cmd: on macOS Cmd+H hides the program, in every
/// program, and never reaches the window.
const HISTORY_KEY: Key = if cfg!(target_os = "macos") { Key::Y } else { Key::H };
const SIDEBAR_W: f32 = 300.0;
const HEADER_H: f32 = 44.0;
/// The room the system's own window buttons take at the left of the header on macOS, and the
/// program's at the right of it elsewhere.
const BUTTONS_LEFT: f32 = if cfg!(target_os = "macos") { 76.0 } else { 0.0 };
const BUTTONS_RIGHT: f32 = if cfg!(target_os = "macos") { 0.0 } else { 116.0 };
const BOTTOM_H: f32 = 64.0;
/// The least the user may zoom out, counted from the scale the picture opens at.
const ZOOM_MIN: f32 = 0.25;

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const PALETTE: [Color32; 6] = [rgb(0xe0, 0x1b, 0x24), rgb(0x2e, 0xc2, 0x7e), rgb(0x35, 0x84, 0xe4), rgb(0xf6, 0xd3, 0x2d), rgb(0, 0, 0), rgb(0xff, 0xff, 0xff)];
pub const TEXT_PALETTE: [Color32; 6] = [rgb(0xa6, 0x1c, 0x2e), rgb(0x26, 0xa3, 0x69), rgb(0x1a, 0x5e, 0xb5), rgb(0xe6, 0xa6, 0x0a), rgb(0, 0, 0), rgb(0xff, 0xff, 0xff)];
pub const HL_PALETTE: [Color32; 6] = [rgb(0xe0, 0x1b, 0x24), rgb(0x2e, 0xc2, 0x7e), rgb(0x35, 0x84, 0xe4), rgb(0xf6, 0xd3, 0x2d), rgb(0x82, 0x3d, 0x9c), rgb(0xff, 0xff, 0xff)];
pub const FILL_PALETTE: [Color32; 7] = [rgb(0xe0, 0x1b, 0x24), rgb(0x2e, 0xc2, 0x7e), rgb(0x35, 0x84, 0xe4), rgb(0xf6, 0xd3, 0x2d), rgb(0, 0, 0), rgb(0xff, 0xff, 0xff), Color32::TRANSPARENT];
pub const SOFT_PALETTE: [Color32; 7] = [rgb(0xf6, 0x61, 0x51), rgb(0x8f, 0xf0, 0xa4), rgb(0x99, 0xc1, 0xf1), rgb(0xf9, 0xf0, 0x6b), rgb(0xff, 0xff, 0xff), rgb(0, 0, 0), Color32::TRANSPARENT];
pub const SOLID_PALETTE: [Color32; 14] = [
    rgb(0xff, 0x66, 0x51),
    rgb(0xe6, 0x61, 0x00),
    rgb(0xf6, 0xd3, 0x2d),
    rgb(0x33, 0xd1, 0x7a),
    rgb(0x35, 0x84, 0xe4),
    rgb(0xc0, 0x61, 0xcb),
    rgb(0xff, 0xd1, 0xdc),
    rgb(0xff, 0xf4, 0xd1),
    rgb(0xd1, 0xff, 0xd1),
    rgb(0xd1, 0xf0, 0xff),
    rgb(0xff, 0xff, 0xff),
    rgb(0, 0, 0),
    rgb(0x77, 0x76, 0x7b),
    Color32::TRANSPARENT,
];
pub const GRAD_PRESETS: [(&str, Color32, Color32, f32); 8] = [
    ("Ember", rgb(0xff, 0x7a, 0x59), rgb(0xc8, 0x1d, 0x4e), 30.0),
    ("Dusk", rgb(0xfb, 0xb0, 0x40), rgb(0xe2, 0x46, 0x6b), 60.0),
    ("Amber", rgb(0xff, 0xe2, 0x59), rgb(0xff, 0x9f, 0x1c), 120.0),
    ("Mint", rgb(0xc9, 0xf7, 0xd4), rgb(0x2f, 0xc6, 0xa0), 150.0),
    ("Lagoon", rgb(0x3f, 0xd6, 0xc6), rgb(0x2b, 0x6f, 0xd6), 120.0),
    ("Violet", rgb(0x6f, 0xa8, 0xff), rgb(0x8a, 0x3f, 0xfc), 60.0),
    ("Night", rgb(0x24, 0x1e, 0x5e), rgb(0x8e, 0x2d, 0xe2), 90.0),
    ("Steel", rgb(0x5e, 0x5c, 0x64), rgb(0x24, 0x1f, 0x31), 160.0),
];

fn soft(c: Color32) -> Color32 {
    lerp_color(c, Color32::WHITE, 0.55)
}

fn hl_color(c: Color32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 102)
}

#[derive(Clone)]
/// A window cloaked while it changes size for the picker or back, see `App::uncloak`.
struct Uncloak {
    /// The size, in physical pixels, at which the window covers the desktop.
    cover: (i32, i32),
    /// Whether the window is going to that size, or back from it to its own.
    to_cover: bool,
    /// The frame on which, and the time at which, the window was first seen at its new size.
    since: Option<(u64, std::time::Instant)>,
    /// Uncloaked by then whatever happens, so the window is never left unseen.
    until: std::time::Instant,
}

/// The picture that was open when a recording took its place, with all that belongs to it.
/// While the recording is there the editor holds a clear sheet of the recording's size, on
/// which is drawn what is shown over it; the picture comes back when the recording goes.
struct Aside {
    base: Option<[u32; 2]>,
    shapes: Vec<Shape>,
    crop: Option<Frame>,
    sheet: Color32,
    settings: Settings,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    project: Option<Project>,
    zoom: f32,
    pan: Vec2,
}

struct Snapshot {
    base: [u32; 2],
    shapes: Vec<Shape>,
    crop: Option<Frame>,
    sheet: Color32,
}

enum Drag {
    Draw(Shape),
    Move { idx: usize, last: P, pushed: bool },
    Handle { idx: usize, which: u8, pushed: bool },
    /// A point that bends the arrow `idx` is held: the one at `at` among its points, or, with
    /// `insert`, a new one that is put there once the hand moves.
    Bend { idx: usize, at: usize, insert: bool, pushed: bool },
    /// The round handle is held: the shape as it was when the handle was caught, and the
    /// angle shown next to the handle.
    Turn { idx: usize, orig: Shape, shown: f32, pushed: bool },
    Pan,
}

/// A screenshot that is taken later.
struct Countdown {
    at: std::time::Instant,
    /// The middle of the window when it was asked for: by the time it is taken the window
    /// may be anywhere.
    near: Option<(i32, i32)>,
    /// Set when the screenshot is taken or called off: the thread that wakes the window stops.
    off: Arc<AtomicBool>,
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Pop {
    Menu,
    /// The ways to take a screenshot: at once or after some seconds.
    Shot,
    Aspect,
    FillPick(FillTarget),
    TextFont,
    GradPresets,
    ImagePresets,
    Custom(ColorTarget),
    Context,
    /// What can be made of the recording in the window: a GIF, a smaller copy, a picture.
    Export,
    /// How fast a part of the recording in the window is played.
    Speed,
    /// What is made of the mouse pointer in a part of the recording in the window.
    Pointer,
    /// Which of the sound of the recording in the window is heard.
    Sound,
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum FillTarget {
    Shape,
    NumFill,
    NumBorder,
    TextFill,
    TextOutline,
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum ColorTarget {
    Sheet,
    Tool,
    Solid,
    GradA,
    GradB,
}

enum Dialog {
    Shortcuts,
    Changelog,
    About,
    Ocr { view: OcrView, langs: String },
    /// A shape just drawn goes past the sheet: should the sheet grow to this frame?
    GrowSheet(Frame),
}

/// What the text extraction dialog shows.
enum OcrView {
    Running,
    Text(String),
    Nothing,
    Failed(String),
}

/// The window that lists the language models.
#[derive(Default)]
struct ModelsWin {
    open: bool,
    query: String,
    notice: Option<String>,
    focus_search: bool,
}

struct Download {
    code: &'static str,
    progress: Arc<models::Progress>,
    rx: mpsc::Receiver<Result<(), models::DownloadError>>,
}

/// Drives the app without a user for a check of the whole text extraction path.
struct DemoOcr {
    langs: Vec<&'static str>,
    asked_for_models: bool,
    started: bool,
}

struct CropState {
    /// The frame: left, top, right, bottom, in the sheet's pixels. It may lie past the sheet.
    rect: [f32; 4],
    /// The handle being dragged (`handle_points`; 8 moves the frame, 9 draws a new one), where
    /// the drag began and the frame as it was then.
    drag: Option<(u8, P, [f32; 4])>,
    /// The part of the sheet the crop view shows, with room around the frame to pull it out.
    world: Frame,
}

/// Taking a band out of the sheet: where the drag that marks it began and where it is now.
/// Whole points, for the direction of the band may turn while it is dragged.
#[derive(Default)]
struct CutState {
    drag: Option<(P, P)>,
}

/// Cropping one picture object. The frame is in the picture's own pixels.
struct ObjCrop {
    /// Which annotation it is.
    idx: usize,
    rect: [f32; 4],
    /// The handle being dragged (`handle_points`; 8 moves the frame, 9 draws a new one), where
    /// the drag began and the frame as it was then.
    drag: Option<(u8, P, [f32; 4])>,
    /// The whole picture for the screen, made on the first frame.
    tex: Option<TextureHandle>,
}

/// An object copied from the sheet. Ctrl+V lays it on the sheet again, as an object of its
/// own kind, for as long as the clipboard still holds the picture of it that went there when
/// it was copied: whatever is copied later, here or in another program, is pasted instead.
struct Clip {
    shape: Shape,
    /// The picture of the object that was put on the clipboard.
    mark: RgbaImage,
    /// How many times it has been pasted: each copy lands a step further from the first.
    pastes: u32,
}

/// Where a copied object lands on the sheet: `step` away from where it was copied for each
/// time it has been pasted, like a duplicate, or in the middle of what is shown when that
/// would leave its middle outside, as on another sheet or after a crop.
fn place_copy(mut shape: Shape, pastes: u32, step: f32, frame: [i32; 4]) -> Shape {
    let d = step * pastes as f32;
    shape.translate([d, d]);
    let b = shape.bounds();
    let c = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
    let [x, y, w, h] = [frame[0] as f32, frame[1] as f32, frame[2] as f32, frame[3] as f32];
    if c[0] < x || c[0] > x + w || c[1] < y || c[1] > y + h {
        shape.translate([(x + w / 2.0 - c[0]).round(), (y + h / 2.0 - c[1]).round()]);
    }
    shape
}

struct Shot {
    path: PathBuf,
    /// What a hand would do before the picture is taken, one step a frame: see `pointer_step`.
    script: std::collections::VecDeque<String>,
    /// Where the scripted pointer is.
    pointer: Pos2,
    /// The run has a script: it says at the end which cursor the pointer shows.
    scripted: bool,
    frames: u32,
    requested: bool,
    result: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    started: std::time::Instant,
}

struct SnippetState {
    open: bool,
    code: String,
    title: String,
    lang: usize,
    theme: usize,
    frame: bool,
    line_numbers: bool,
    pop: Option<u8>,
}

/// The open picture as a project of the history.
struct Project {
    id: String,
    created: u64,
    /// The pictures it has, and the files they are kept in.
    names: Vec<history::Named>,
    /// The number the next picture file takes.
    next: u32,
    /// `project.json` as it was last handed over to be written.
    saved: String,
}

/// The recording on the screen as a project of the history: what is done to it is written
/// there as it is done, and the file of the recording is left as it is.
struct Film {
    id: String,
    /// Which recording of this window it is.
    serial: u64,
    /// Its small picture is in its folder.
    thumbed: bool,
}

/// A project as the list shows it.
struct Card {
    name: String,
    tex: Option<TextureHandle>,
    /// It is a recording, not a picture.
    film: bool,
}

/// What the History window asks before it deletes.
enum Confirm {
    /// One project: its folder and its name.
    Delete(String, String),
    Clear,
}

#[derive(Default)]
struct HistoryWin {
    open: bool,
    confirm: Option<Confirm>,
}

pub struct App {
    /// The size of the sheet as it was opened; `None` while nothing is open. The picture
    /// itself is the first of `shapes`, an object like any other.
    base: Option<[u32; 2]>,
    shapes: Vec<Shape>,
    /// The part of the sheet that is shown and saved, when it is not exactly `base`. It may
    /// reach past it, which makes the sheet larger.
    crop: Option<Frame>,
    /// The colour of the sheet where no picture covers it.
    sheet: Color32,
    /// The longest side of a picture the screen can show, as the graphics card says.
    max_texture: i32,
    settings: Settings,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    file_name: String,
    file_location: String,
    file_dir: Option<PathBuf>,

    /// Where the history is kept; `None` when the program has no folder for it.
    history_root: Option<PathBuf>,
    /// Writes projects to the history, on a thread of its own.
    saver: Option<history::Saver>,
    /// The open picture, if it is in the history.
    project: Option<Project>,
    /// When the picture was last drawn anew, until it is written to the history.
    changed_at: Option<std::time::Instant>,
    /// The projects of the history, the newest first.
    history: Vec<history::Entry>,
    /// The names and the small pictures of the projects shown so far.
    cards: HashMap<String, Card>,
    history_win: HistoryWin,
    /// The project whose row in the side panel asks whether it is to be deleted.
    history_ask: Option<String>,
    /// Where the list of what can be made of a recording opens: above its button at the
    /// bottom of the side panel.
    export_at: Pos2,
    /// The recording that is being started or made: its project and its file, which lies
    /// in the folder of the project as the pictures of a screenshot do.
    film_coming: Option<(String, PathBuf)>,
    /// The undo steps of the last few projects left in this window, for coming back to them.
    undo_stash: Vec<(String, Vec<Snapshot>, Vec<Snapshot>)>,
    /// The last writing to the history failed, and the user has been told.
    history_failed: bool,
    /// Whether the window had the keyboard a frame ago.
    was_focused: bool,

    tool: Tool,
    tool_color: [Color32; 11],
    tool_size: [f32; 11],
    shape_fill: Color32,
    num_fill: Color32,
    num_border: Color32,
    text_fill: Color32,
    text_outline: Color32,
    text_font: FontChoice,
    text_size: f32,

    /// How much the user has zoomed, counted from the scale the picture opens at.
    zoom: f32,
    /// The most `zoom` may be: enough to see the picture four times its real size.
    zoom_max: f32,
    pan: Vec2,
    texture: Option<TextureHandle>,
    /// The picture as it is shown, for the eyedropper to take colours from.
    shown: Option<RgbaImage>,
    /// The eyedropper of the colour picker is on: a click on the picture takes its colour.
    dropper: bool,
    /// The colour the eyedropper took, for the open colour picker to use.
    dropped: Option<Color32>,
    /// The picture of a healing stroke being drawn, kept until it is drawn on the screen.
    heal_preview: Option<TextureHandle>,
    layout: Layout,
    dirty: bool,
    img_rect: Rect,
    disp_scale: f32,
    /// What is seen of the picture on the screen. That is where `img_rect` is, unless a
    /// recording is shown larger around its pointer: then `img_rect` is where the picture
    /// would be at that size, and this the part of the screen it is seen in.
    seen_rect: Rect,

    drag: Option<Drag>,
    selected: Option<usize>,
    editing_text: Option<usize>,
    /// The censor block drawn last with the tool still in hand: the size slider acts on it.
    fresh_censor: Option<usize>,
    /// The slider is being pulled and what it changes is already remembered for undo.
    size_pull: bool,
    /// A stroke of the pen or the healing brush whose size was changed while it is drawn is
    /// made of pieces, one for each size: those already finished, until it is let go.
    stroke_done: Vec<Shape>,
    text_buf: String,
    pop: Option<(Pop, Pos2)>,
    pop_opened_frame: u64,
    pop_just_closed: Option<Pop>,
    /// Where the popover was drawn in this frame, if one was.
    pop_rect: Option<Rect>,
    /// Where the options of the tool lie in the side panel: a press there, as in a popover
    /// they open, leaves the text being written open, so that they act on it.
    options_rect: Rect,
    /// The opening of the colour picker whose first change was remembered for undo.
    picker_undo: u64,
    crop_mode: Option<CropState>,
    obj_crop: Option<ObjCrop>,
    /// The Cut Out tool, while it is on.
    cut: Option<CutState>,
    /// A band of lines (across the sheet) or of columns, and how its edges are left.
    cut_rows: bool,
    cut_edge: CutEdge,
    toast: Option<(String, f64)>,
    /// The object copied with Ctrl+C, for Ctrl+V to put on the sheet again.
    clip: Option<Clip>,
    dialog: Option<Dialog>,
    clipboard: Option<arboard::Clipboard>,
    capture_rx: Option<mpsc::Receiver<Result<capture::Capture, String>>>,
    capture_hidden: bool,
    /// Windows: the captured screen, while the user chooses what to take from it.
    picker: Option<picker::Picker>,
    /// Where the window was before it was put over the whole desktop for the picker; `None`
    /// with a picker shown means the window is full-screen on one monitor instead.
    covered: Option<cover::Saved>,
    /// The window, to keep it out of the screenshot while one is taken.
    win: Option<cover::Handle>,
    /// The window is cloaked while it changes from its own size to the picker over the
    /// desktop and back, and is uncloaked once it has drawn what it now shows: until then it
    /// would show a blank window, or its last picture stretched or squeezed.
    uncloak: Option<Uncloak>,
    /// Whether the picker draws the mouse pointer into the screenshot; kept until the program closes.
    show_pointer: bool,
    /// Started with `--capture` for one screenshot: closes if the user cancels it.
    capture_only: bool,
    /// Whether the window was last seen maximised while it was shown as itself (not minimised,
    /// hidden for a capture or over the desktop for the picker); kept when the program closes,
    /// so that it opens maximised again next time.
    maximized: Option<bool>,
    /// A window started for one screenshot is maximised once it is shown, if it was last time.
    maximize_when_shown: bool,
    /// A screenshot asked for with a delay, while its seconds are counted down.
    countdown: Option<Countdown>,
    /// Recording the screen: its windows and the recording that is going on.
    rec: crate::record_view::State,
    /// The window a recording is watched in, and a recording that is to be opened in it.
    video: crate::video_view::State,
    to_watch: Option<PathBuf>,
    /// The recording on the screen as a project of the history, if the history is kept.
    film: Option<Film>,
    /// The project a recording is being opened from: its file, and the project.
    film_wanted: Option<(PathBuf, String)>,
    /// The picture put aside for the recording on the screen, and which recording that is.
    video_doc: Option<(u64, Aside)>,
    /// Running in the background, as last read or set; `None` where it is not supported.
    bg_prefs: Option<background::Prefs>,
    prefs: preferences::Preferences,
    prefs_win: preferences::Window,
    update: crate::update_view::State,
    snippet: SnippetState,
    bg_presets: Vec<Arc<RgbaImage>>,
    bg_preset_tex: Vec<TextureHandle>,
    bg_preview_tex: Option<(usize, TextureHandle)>,
    shot: Option<Shot>,
    frame_no: u64,
    demo_capture: bool,
    demo_countdown: bool,

    /// Where the language models are kept, if the system has a place for them.
    tessdata: Option<PathBuf>,
    /// Models that are on disk, in catalogue order.
    installed: Vec<&'static str>,
    /// Languages to read, in the order they were ticked.
    ocr_langs: Vec<&'static str>,
    downloads: Vec<Download>,
    models_win: ModelsWin,
    ocr_rx: Option<mpsc::Receiver<Result<String, String>>>,
    demo_ocr: Option<DemoOcr>,
    /// Listening for the program started again while this window is open, to take on what it
    /// was started for: a screenshot or a file opens here, in place of a window of its own.
    instance: Option<crate::instance::Listener>,
    /// What the window was started for besides opening (a screenshot after a delay, a
    /// recording), done once it is up.
    then: Option<crate::instance::Ask>,
    /// The activation token of a click in the tray that stopped the recording: the window
    /// comes back to the front with it when the recording is saved.
    raise_token: Option<String>,
    /// The recording is over and the window is to come back.
    coming_back: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, screenshot: Option<PathBuf>, open_path: Option<PathBuf>, capture_only: bool, then: Option<crate::instance::Ask>) -> Self {
        let mut tool_color = [PALETTE[0]; 11];
        tool_color[Tool::Pen as usize] = PALETTE[4];
        tool_color[Tool::Text as usize] = TEXT_PALETTE[4];
        tool_color[Tool::Line as usize] = PALETTE[2];
        tool_color[Tool::Arrow as usize] = PALETTE[0];
        tool_color[Tool::Highlighter as usize] = HL_PALETTE[3];
        tool_color[Tool::Number as usize] = TEXT_PALETTE[0];
        let mut tool_size = [8.0f32; 11];
        tool_size[Tool::Pen as usize] = 14.0;
        tool_size[Tool::Line as usize] = 5.0;
        tool_size[Tool::Arrow as usize] = 5.0;
        tool_size[Tool::Rect as usize] = 4.0;
        tool_size[Tool::Oval as usize] = 4.0;
        tool_size[Tool::Highlighter as usize] = 16.0;
        tool_size[Tool::Number as usize] = 9.0;
        tool_size[Tool::Censor as usize] = CENSOR_SIZE;
        tool_size[Tool::Heal as usize] = 10.0;

        let bg_presets: Vec<Arc<RgbaImage>> = (0..sample::BG_PRESET_NAMES.len()).map(|i| Arc::new(sample::bg_preset(i))).collect();
        let bg_preset_tex = bg_presets
            .iter()
            .enumerate()
            .map(|(i, img)| {
                let small = image::imageops::thumbnail(img.as_ref(), 240, 150);
                let ci = egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw());
                cc.egui_ctx.load_texture(format!("bgpreset{i}"), ci, egui::TextureOptions::LINEAR)
            })
            .collect();
        let mut settings = Settings::default();
        settings.bg_image = Some(bg_presets[0].clone());

        // a run that takes a picture of the window keeps out of the user's history
        let history_root = if screenshot.is_some() && std::env::var_os("SKRINCHIK_DATA_DIR").is_none() { None } else { history::root() };
        // and does not take on what the user's program is started for
        let instance = if screenshot.is_some() && std::env::var_os("SKRINCHIK_DATA_DIR").is_none() {
            None
        } else {
            let ctx = cc.egui_ctx.clone();
            crate::instance::listen(move || ctx.request_repaint())
        };
        let saver = history_root.is_some().then(|| {
            let ctx = cc.egui_ctx.clone();
            history::Saver::new(move || ctx.request_repaint())
        });

        let mut app = App {
            base: None,
            shapes: Vec::new(),
            crop: None,
            sheet: Color32::WHITE,
            max_texture: MAX_SHEET,
            settings,
            undo: Vec::new(),
            redo: Vec::new(),
            file_name: String::new(),
            file_location: String::new(),
            file_dir: None,
            history_root,
            saver,
            project: None,
            changed_at: None,
            history: Vec::new(),
            cards: HashMap::new(),
            history_win: HistoryWin::default(),
            history_ask: None,
            film_coming: None,
            export_at: Pos2::ZERO,
            undo_stash: Vec::new(),
            history_failed: false,
            was_focused: true,
            tool: Tool::Select,
            tool_color,
            tool_size,
            shape_fill: Color32::TRANSPARENT,
            num_fill: SOFT_PALETTE[0],
            num_border: Color32::TRANSPARENT,
            text_fill: Color32::WHITE,
            text_outline: Color32::TRANSPARENT,
            text_font: FontChoice::Sans,
            text_size: 22.0,
            zoom: 1.0,
            zoom_max: 5.0,
            pan: Vec2::ZERO,
            texture: None,
            shown: None,
            dropper: false,
            dropped: None,
            heal_preview: None,
            layout: Layout::default(),
            dirty: true,
            img_rect: Rect::NOTHING,
            disp_scale: 1.0,
            seen_rect: Rect::NOTHING,
            drag: None,
            obj_crop: None,
            cut: None,
            cut_rows: true,
            cut_edge: CutEdge::Straight,
            selected: None,
            editing_text: None,
            fresh_censor: None,
            size_pull: false,
            stroke_done: Vec::new(),
            text_buf: String::new(),
            pop: None,
            pop_opened_frame: 0,
            pop_just_closed: None,
            pop_rect: None,
            options_rect: Rect::NOTHING,
            picker_undo: 0,
            crop_mode: None,
            toast: None,
            clip: None,
            dialog: None,
            clipboard: arboard::Clipboard::new().ok(),
            capture_rx: None,
            capture_hidden: false,
            picker: None,
            covered: None,
            win: cover::handle(cc),
            uncloak: None,
            show_pointer: false,
            capture_only,
            maximized: None,
            maximize_when_shown: capture_only && screenshot.is_none() && starts_maximized(),
            countdown: None,
            rec: Default::default(),
            video: Default::default(),
            to_watch: None,
            film: None,
            film_wanted: None,
            video_doc: None,
            bg_prefs: background::supported().then(background::Prefs::load),
            prefs: preferences::Preferences::load(),
            prefs_win: preferences::Window::default(),
            update: Default::default(),
            snippet: SnippetState {
                open: false,
                code: snippet::SAMPLE_CODE.to_string(),
                title: "example.c".into(),
                lang: 0,
                theme: 0,
                frame: true,
                line_numbers: true,
                pop: None,
            },
            bg_presets,
            bg_preset_tex,
            bg_preview_tex: None,
            shot: None,
            frame_no: 0,
            then,
            raise_token: None,
            coming_back: false,
            demo_capture: false,
            demo_countdown: false,
            tessdata: models::tessdata_dir(),
            installed: Vec::new(),
            ocr_langs: models::load_languages(),
            downloads: Vec::new(),
            models_win: ModelsWin::default(),
            ocr_rx: None,
            demo_ocr: None,
            instance,
        };
        if let Some(dir) = &app.tessdata {
            models::sweep_partial(dir, std::time::Duration::from_secs(3600));
        }
        app.refresh_installed();
        app.refresh_history();
        if let Some(p) = open_path {
            app.open_path(&p);
        }
        if capture_only {
            if let Some(h) = app.win {
                cover::cloak(h, true);
            }
            app.start_capture(&cc.egui_ctx);
        }
        if let Some(path) = screenshot {
            if app.base.is_none() {
                app.set_image(sample::sample_image(), tr("Sample").into(), tr("Built-in").into(), None, false);
            }
            // "press 400,300; move 420,330; release; key Enter": the pointer and the keys worked
            // without a hand, for checking what a still picture of the window cannot show
            let script: std::collections::VecDeque<String> = std::env::var("SKRINCHIK_POINTER").unwrap_or_default().split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            let scripted = !script.is_empty();
            app.shot = Some(Shot { path, script, pointer: Pos2::ZERO, scripted, frames: 0, requested: false, result: Arc::new(Mutex::new(None)), started: std::time::Instant::now() });
            // Optional state to photograph, for checking other screens.
            if let Ok(state) = std::env::var("SKRINCHIK_STATE") {
                app.apply_demo_state(&state);
            }
        }
        app
    }

    fn apply_demo_state(&mut self, state: &str) {
        for part in state.split(',') {
            match part.trim() {
                "welcome" => {
                    self.base = None;
                    self.dirty = true;
                }
                "solid" => self.settings.mode = BgMode::Solid,
                "gradient" => self.settings.mode = BgMode::Gradient,
                "image" => self.settings.mode = BgMode::Image,
                "snippet" => self.snippet.open = true,
                "shortcuts" => self.dialog = Some(Dialog::Shortcuts),
                "changelog" => self.dialog = Some(Dialog::Changelog),
                // the window of updates as it is with a newer version found, with one the
                // program can install by itself, while it installs, with none and with no answer
                "update" => self.update.show_as("found"),
                "update-msi" => self.update.show_as("msi"),
                // on RHEL: before the package is installed with dnf, and once it is
                "update-rpm" => self.update.show_as("rpm"),
                "update-rpm-done" => self.update.show_as("rpm-done"),
                "update-install" => self.update.show_as("install"),
                "update-none" => self.update.show_as("none"),
                "update-error" => self.update.show_as("error"),
                "models" => self.open_models(None),
                "history" => self.open_history(),
                // the question before the whole history is deleted
                "history-clear" => {
                    self.open_history();
                    self.history_win.confirm = Some(Confirm::Clear);
                }
                "prefs" => self.prefs_win.open = true,
                // the sound of the recordings, with the microphones to choose from
                "prefs-sound" => self.prefs_win.pretend_sound(),
                "prefs-help" => {
                    self.prefs_win.open = true;
                    self.prefs_win.show_help();
                }
                "crop" => self.toggle_crop(),
                // the frame pulled past the picture on the left and below, on a clear sheet
                "crop-wider" => {
                    self.apply_demo_state("crop");
                    if let (Some([w, h]), Some(cm)) = (self.base, self.crop_mode.as_mut()) {
                        cm.rect = [-120.0, 40.0, w as f32 - 200.0, h as f32 + 90.0];
                    }
                    self.sheet = Color32::TRANSPARENT;
                }
                "crop-wider-done" => {
                    self.apply_demo_state("crop-wider");
                    self.sheet = Color32::WHITE;
                    self.apply_crop();
                }
                "cut" => self.toggle_cut(),
                "rotate" => self.rotate(true),
                // a band across the picture taken out, with its edges shaped one of the ways
                "cut-gap" | "cut-torn" | "cut-zigzag" | "cut-wave" | "cut-frayed" => {
                    self.cut_edge = match part.trim() {
                        "cut-gap" => CutEdge::Gap,
                        "cut-zigzag" => CutEdge::Zigzag,
                        "cut-wave" => CutEdge::Wave,
                        "cut-frayed" => CutEdge::Frayed,
                        _ => CutEdge::Torn,
                    };
                    self.disp_scale = 1.0;
                    self.apply_cut(self.cut_rows, 250.0, 420.0);
                }
                "cut-columns" => {
                    self.cut_rows = false;
                    self.disp_scale = 1.0;
                    self.apply_cut(self.cut_rows, 380.0, 620.0);
                }
                // a torn band across the picture and one down it: where they cross no paper
                // is left, and no shadow falls
                "cut-cross" => {
                    self.apply_demo_state("cut-torn,cut-columns");
                    self.cut_rows = true;
                }
                // torn bands that reach the lower and the right end of the sheet: each edge is
                // left as the end of the sheet, with its shadow under it
                "cut-end" => {
                    self.cut_edge = CutEdge::Torn;
                    self.disp_scale = 1.0;
                    for rows in [true, false] {
                        let f = self.frame();
                        let len = if rows { f[3] } else { f[2] } as f32;
                        self.cut_rows = rows;
                        self.apply_cut(rows, len - 160.0, len);
                    }
                    self.cut_rows = true;
                }
                "context" => {
                    self.apply_demo_state("shapes");
                    self.tool = Tool::Select;
                    self.selected = Some(1);
                    self.pop = Some((Pop::Context, pos2(640.0, 250.0)));
                }
                "insert" => {
                    let pic = image::imageops::resize(&sample::bg_preset(1), 480, 300, image::imageops::FilterType::Triangle);
                    self.insert_picture(pic);
                }
                "insert-crop" => {
                    self.apply_demo_state("insert");
                    if let Some(i) = self.selected {
                        self.begin_obj_crop(i);
                    }
                    if let Some(oc) = &mut self.obj_crop {
                        oc.rect = [70.0, 40.0, 400.0, 250.0];
                    }
                }
                // the same crop confirmed: the kept part stays where it was
                "insert-cropped" => {
                    self.apply_demo_state("insert-crop");
                    self.apply_obj_crop();
                }
                "capture" => self.demo_capture = true,
                "shot-menu" => {
                    self.pop = Some((Pop::Shot, pos2(27.0, 45.0)));
                }
                // the seconds to a screenshot being counted down: long enough for the picture
                "countdown" => self.demo_countdown = true,
                // recording the screen: the question about the codec, a recording going on
                // and what became of it ("record-ask", "record-going", "record-saved"...)
                s if s.starts_with("record-") => self.rec.show_as(&s["record-".len()..]),
                // a recording being watched ("video"), and being played ("video-playing")
                s if s.starts_with("video") => self.video.show_as(s.strip_prefix("video-").unwrap_or("")),
                // a recording opened over the picture that is open, as from the Open File window
                s if s.starts_with("watch=") => self.to_watch = Some(PathBuf::from(&s["watch=".len()..])),
                "menu" => {
                    self.pop = Some((Pop::Menu, pos2(126.0, 46.0)));
                }
                "shapes" => {
                    let red = PALETTE[0];
                    self.shapes.push(Shape::Arrow { a: [300.0, 470.0], b: [560.0, 300.0], color: red, width: 8.0, bend: vec![] });
                    self.shapes.push(Shape::Rect { a: [600.0, 60.0], b: [920.0, 400.0], color: red, width: 6.0, fill: Color32::TRANSPARENT, angle: 0.0 });
                    self.shapes.push(Shape::Number { pos: [580.0, 60.0], radius: 22.0, color: Color32::BLACK, fill: SOFT_PALETTE[0], border: Color32::TRANSPARENT });
                    self.shapes.push(Shape::Pen { pts: vec![[120.0, 160.0], [160.0, 190.0], [200.0, 240.0], [230.0, 260.0]], color: Color32::BLACK, width: 14.0 });
                    self.dirty = true;
                }
                // a text in a box of its own width and height, selected: its lines are broken
                "text-box" => {
                    self.shapes.push(Shape::Text {
                        pos: [140.0, 120.0],
                        text: "A note in a box: pull a side of the frame and the lines are broken to fit. Перенос строк работает и здесь.".into(),
                        color: Color32::BLACK,
                        size: 30.0,
                        fill: SOFT_PALETTE[0],
                        outline: Color32::TRANSPARENT,
                        font: FontChoice::Sans,
                        area: [420.0, 300.0],
                        angle: 0.0,
                    });
                    self.selected = Some(self.shapes.len() - 1);
                    self.dirty = true;
                }
                // shapes turned by an angle: a square on its corner, an oval, a censor block and
                // a picture; the square is selected
                "shapes-turned" => {
                    let red = PALETTE[0];
                    let pic = image::imageops::resize(&sample::bg_preset(1), 240, 150, image::imageops::FilterType::Triangle);
                    let pic = Arc::new(Picture::new(pic));
                    self.shapes.push(Shape::Image { a: [120.0, 380.0], b: [360.0, 530.0], pic, src: [0.0, 0.0, 240.0, 150.0], angle: -15.0 });
                    self.shapes.push(Shape::Oval { a: [80.0, 80.0], b: [330.0, 200.0], color: red, width: 6.0, fill: SOFT_PALETTE[1], angle: 30.0 });
                    self.shapes.push(Shape::Censor { a: [640.0, 120.0], b: [900.0, 320.0], block: 18.0, angle: 20.0 });
                    self.shapes.push(Shape::Rect { a: [430.0, 330.0], b: [610.0, 510.0], color: red, width: 6.0, fill: Color32::TRANSPARENT, angle: 45.0 });
                    self.selected = Some(self.shapes.len() - 1);
                    self.dirty = true;
                }
                // a text turned by an angle, selected: its frame and its handles turn with it
                "text-turned" => {
                    self.shapes.push(Shape::Text {
                        pos: [260.0, 220.0],
                        text: "Turned by thirty degrees\nПовёрнутый текст".into(),
                        color: Color32::BLACK,
                        size: 34.0,
                        fill: Color32::WHITE,
                        outline: Color32::TRANSPARENT,
                        font: FontChoice::SansBold,
                        area: [0.0, 0.0],
                        angle: -30.0,
                    });
                    self.selected = Some(self.shapes.len() - 1);
                    self.dirty = true;
                }
                // "ocr" reads the picture with the remembered languages; "ocr:eng+rus" downloads
                // those models first if they are missing. The second form needs the network.
                "ocr" => self.demo_ocr = Some(DemoOcr { langs: Vec::new(), asked_for_models: false, started: false }),
                t if t.starts_with("ocr:") => {
                    let langs = t[4..].split('+').filter_map(|c| models::find(c).map(|m| m.code)).collect();
                    self.demo_ocr = Some(DemoOcr { langs, asked_for_models: false, started: false });
                }
                t => {
                    if let Some(tool) = Tool::GRID.iter().chain([&Tool::Heal]).find(|x| x.name().eq_ignore_ascii_case(t)) {
                        self.tool = *tool;
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ document ops

    /// Opens a picture in place of the open one. With `keep` it becomes a project of the
    /// history (the built-in sample does not).
    fn set_image(&mut self, img: RgbaImage, name: String, location: String, dir: Option<PathBuf>, keep: bool) {
        // a picture takes the place of a recording, and of the picture put aside for it;
        // what was done to the recording is written to its project first
        if self.video.open() {
            self.finish_text();
            self.video_frame();
            self.leave_video();
        } else {
            self.video.close();
            self.video_left();
        }
        if self.history_root.is_some() {
            // the picture it takes the place of stays in the history, with what was drawn on it
            self.leave_project();
        } else if self.base.is_some() {
            self.push_undo();
        }
        // the picture is laid on a sheet of its own size as the first object
        let (w, h) = (img.width().max(1), img.height().max(1));
        let pic = Arc::new(Picture::whole(&img));
        // a picture with clear parts keeps them: its sheet is clear too
        self.sheet = if pic.opaque() { Color32::WHITE } else { Color32::TRANSPARENT };
        self.base = Some([w, h]);
        self.shapes = vec![Shape::Image { a: [0.0, 0.0], b: [w as f32, h as f32], pic, src: [0.0, 0.0, w as f32, h as f32], angle: 0.0 }];
        self.fresh_censor = None;
        self.crop = None;
        self.crop_mode = None;
        self.obj_crop = None;
        self.cut = None;
        self.selected = None;
        self.editing_text = None;
        self.file_name = name;
        self.file_location = location;
        self.file_dir = dir;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.dirty = true;
        if keep && self.history_root.is_some() {
            let created = history::now();
            self.project = Some(Project { id: history::new_id(created), created, names: Vec::new(), next: 0, saved: String::new() });
            // at once: the picture is in the history before anything is drawn on it
            self.save_project();
        }
    }

    /// What the program, started again while this window is open, asks of it. Each is
    /// answered: no, and the program opens a window of its own.
    fn take_asked(&mut self, ctx: &egui::Context) {
        use crate::instance::Ask;
        while let Some(asked) = self.instance.as_ref().and_then(|l| l.take()) {
            // too late: the program that asked has opened its own window by now
            if !asked.in_time() {
                asked.answer(false);
                continue;
            }
            // a screenshot being taken or about to be: the window is out of the way meanwhile
            let taking = self.capture_rx.is_some() || self.picker.is_some() || self.countdown.is_some();
            // recording the screen, or writing a recording: nothing else is started here
            let busy = self.rec.open() || self.video.locked();
            let took = match asked.ask.clone() {
                // already being taken: the second is the same screenshot
                Ask::Capture(_) if self.capture_rx.is_some() || self.picker.is_some() => true,
                Ask::Capture(_) if busy || self.countdown.is_some() => false,
                Ask::Capture(area) => {
                    if let Some(area) = area {
                        picker::remember(area);
                    }
                    self.start_capture(ctx);
                    self.capture_rx.is_some()
                }
                Ask::Open(_) if busy || taking => false,
                Ask::Open(path) => {
                    // answered first: a large picture could take longer to open than the
                    // program that asked waits, and it would open it a second time
                    asked.answer(true);
                    self.open_path(&path);
                    self.come_forward(ctx);
                    continue;
                }
                Ask::Show => {
                    if !taking {
                        self.come_forward(ctx);
                    }
                    true
                }
                Ask::Delayed(_) | Ask::Record if busy || taking => false,
                // from the tray icon
                Ask::Delayed(secs) => {
                    self.start_countdown(ctx, secs);
                    self.countdown.is_some()
                }
                Ask::Record => {
                    self.start_recording(ctx);
                    self.rec.open()
                }
                Ask::StopRecording(token) => {
                    let stopped = self.rec.stop();
                    if stopped {
                        // given to the compositor once the recording is saved and opened
                        self.raise_token = token;
                    }
                    stopped
                }
            };
            asked.answer(took);
        }
    }

    /// Opens the pictures macOS has told the window of. One after another in this window, each
    /// staying in the history; or each in a window of its own, where the user wants that or
    /// this window is busy.
    #[cfg(target_os = "macos")]
    fn take_opened(&mut self, ctx: &egui::Context) {
        let (files, starts) = crate::open_with::take(ctx);
        for (i, file) in files.iter().enumerate() {
            let taking = self.capture_rx.is_some() || self.picker.is_some() || self.countdown.is_some();
            let busy = taking || self.rec.open() || self.video.locked();
            if (starts && i == 0) || (crate::instance::wanted() && !busy) {
                self.open_path(file);
                self.come_forward(ctx);
            } else {
                crate::background::open_file(file);
            }
        }
    }

    /// Notes whether the window is maximised while it is shown as itself, for `on_exit` to keep.
    fn note_maximized(&mut self, ctx: &egui::Context) {
        if self.capture_hidden || self.capture_rx.is_some() || self.picker.is_some() || self.covered.is_some() {
            return;
        }
        let (maximized, minimized, fullscreen) =
            ctx.input(|i| (i.viewport().maximized, i.viewport().minimized, i.viewport().fullscreen));
        if minimized == Some(true) || fullscreen == Some(true) {
            return;
        }
        if let Some(m) = maximized {
            self.maximized = Some(m);
        }
    }

    /// Brings the window in front of the others, where the system lets a program do that.
    fn come_forward(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn open_path(&mut self, p: &std::path::Path) {
        // a recording is watched, not edited; it is opened when the window is next drawn
        if crate::video_view::AVAILABLE && is_recording(p) {
            self.to_watch = Some(p.to_path_buf());
            return;
        }
        // a recording on the screen gives way only to a picture that could be opened
        match image::open(p) {
            Ok(img) => {
                let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| tr("Image").into());
                let dir = p.parent().map(|d| d.to_path_buf());
                let loc = dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default();
                self.set_image(img.to_rgba8(), name, loc, dir, true);
            }
            Err(e) => self.show_toast(trf("Couldn't open the image: {}", &[&e])),
        }
    }

    fn snapshot(&self) -> Option<Snapshot> {
        self.base.map(|base| Snapshot { base, shapes: self.shapes.clone(), crop: self.crop, sheet: self.sheet })
    }

    /// The part of the sheet that is shown and saved.
    fn frame(&self) -> Frame {
        let [w, h] = self.base.unwrap_or([1, 1]);
        self.crop.unwrap_or([0, 0, w as i32, h as i32])
    }

    /// How many pictures at the bottom of the stack cover the whole sheet: as a rule one, the
    /// screenshot itself.
    fn backdrops(&self) -> usize {
        let f = self.frame();
        self.shapes.iter().take_while(|s| covers(s, f)).count()
    }

    fn push_undo(&mut self) {
        if let Some(s) = self.snapshot() {
            self.undo.push(s);
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    fn restore(&mut self, s: Snapshot) {
        self.base = Some(s.base);
        self.shapes = s.shapes;
        self.fresh_censor = None;
        self.crop = s.crop;
        self.sheet = s.sheet;
        self.obj_crop = None;
        if let Some(cut) = &mut self.cut {
            cut.drag = None;
        }
        // the crop view is of the sheet as it was: it starts again from the restored frame
        if self.crop_mode.is_some() {
            self.crop_mode = None;
            self.toggle_crop();
        }
        self.selected = None;
        self.editing_text = None;
        self.dirty = true;
    }

    fn do_undo(&mut self) {
        self.finish_text();
        if let Some(s) = self.undo.pop() {
            if let Some(cur) = self.snapshot() {
                self.redo.push(cur);
            }
            self.restore(s);
        }
    }

    fn do_redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            if let Some(cur) = self.snapshot() {
                self.undo.push(cur);
            }
            self.restore(s);
        }
    }

    /// Removes everything drawn on the sheet. Pictures stay: they are not annotations.
    fn clear_all(&mut self) {
        self.leave_obj_crop();
        if self.shapes.iter().any(|s| !matches!(s, Shape::Image { .. })) {
            self.push_undo();
            self.shapes.retain(|s| matches!(s, Shape::Image { .. }));
            self.fresh_censor = None;
            self.selected = None;
            self.editing_text = None;
            self.dirty = true;
        }
    }

    fn duplicate_selected(&mut self) {
        self.leave_obj_crop();
        let Some(i) = self.selected else { return };
        let Some(mut s) = self.shapes.get(i).cloned() else { return };
        self.push_undo();
        let off = 16.0 / self.disp_scale.max(0.01);
        s.translate([off, off]);
        self.shapes.push(s);
        self.selected = Some(self.shapes.len() - 1);
        self.dirty = true;
    }

    /// Move the selected annotation to the top (`front`) or bottom of the stack.
    fn restack_selected(&mut self, front: bool) {
        self.leave_obj_crop();
        let Some(i) = self.selected else { return };
        if i >= self.shapes.len() {
            return;
        }
        // a drawn shape sent to the back stays above the screenshot, or it would be hidden
        let target = if front {
            self.shapes.len() - 1
        } else if matches!(self.shapes[i], Shape::Image { .. }) {
            0
        } else {
            self.backdrops().min(i)
        };
        if i == target {
            return;
        }
        self.push_undo();
        let s = self.shapes.remove(i);
        self.shapes.insert(target, s);
        self.selected = Some(target);
        self.dirty = true;
    }

    fn delete_selected(&mut self) {
        self.leave_obj_crop();
        if let Some(i) = self.selected.take() {
            if i < self.shapes.len() {
                self.push_undo();
                self.shapes.remove(i);
                self.dirty = true;
            }
        }
    }

    fn rotate(&mut self, clockwise: bool) {
        // the sheet over a recording is the recording's: its size and its frame are not turned
        if self.video.open() {
            return;
        }
        let Some([w, h]) = self.base else { return };
        self.finish_text();
        self.leave_obj_crop();
        self.crop_mode = None;
        self.push_undo();
        turn_shapes(&mut self.shapes, clockwise, w as f32, h as f32);
        if let Some([x, y, cw, ch]) = self.crop {
            let (w, h) = (w as i32, h as i32);
            let f = move |p: [i32; 2]| if clockwise { [h - p[1], p[0]] } else { [p[1], w - p[0]] };
            let (a, b) = (f([x, y]), f([x + cw, y + ch]));
            self.crop = Some([a[0].min(b[0]), a[1].min(b[1]), (a[0] - b[0]).abs(), (a[1] - b[1]).abs()]);
        }
        self.base = Some([h, w]);
        self.dirty = true;
    }

    fn render_full(&self) -> Option<RgbaImage> {
        self.base?;
        Some(render(&self.shapes, self.frame(), self.sheet, &self.settings).0)
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), f64::NAN));
    }

    /// Ctrl+C with an object selected: the object is remembered for Ctrl+V, and a picture of
    /// it alone goes to the clipboard for other programs. False when nothing is selected, or
    /// only the screenshot itself, which is copied with all that is on it as the Copy button
    /// does.
    fn copy_selected(&mut self) -> bool {
        let Some(i) = self.selected.filter(|i| *i < self.shapes.len() && *i >= self.backdrops()) else { return false };
        let Some(mark) = object_picture(&self.shapes, i, self.sheet) else { return false };
        let data = arboard::ImageData { width: mark.width() as usize, height: mark.height() as usize, bytes: mark.as_raw().clone().into() };
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        if let Some(Err(e)) = self.clipboard.as_mut().map(|c| c.set_image(data)) {
            self.clip = None;
            self.show_toast(trf("Copy failed: {}", &[&e]));
            return true;
        }
        self.clip = Some(Clip { shape: self.shapes[i].clone(), mark, pastes: 0 });
        self.show_toast(tr("Object Copied"));
        true
    }

    /// Ctrl+V after an object was copied here: lays a copy of it on the sheet and selects it.
    /// False when no object was copied, or when the clipboard has held something else since.
    fn paste_object(&mut self) -> bool {
        let Some(clip) = &self.clip else { return false };
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        let ours = match self.clipboard.as_mut() {
            // with no clipboard to ask, the object was not put there either
            None => true,
            Some(cb) => cb.get_image().is_ok_and(|img| same_picture(&clip.mark, img.width, img.height, &img.bytes)),
        };
        if !ours {
            self.clip = None;
            return false;
        }
        let pastes = clip.pastes + 1;
        let shape = place_copy(clip.shape.clone(), pastes, 16.0 / self.disp_scale.max(0.01), self.frame());
        self.finish_text();
        self.leave_obj_crop();
        self.crop_mode = None;
        self.cut = None;
        self.push_undo();
        self.shapes.push(shape);
        self.tool = Tool::Select;
        self.fresh_censor = None;
        self.selected = Some(self.shapes.len() - 1);
        if let Some(clip) = self.clip.as_mut() {
            clip.pastes = pastes;
        }
        self.dirty = true;
        true
    }

    fn copy_image(&mut self) {
        let Some(img) = self.render_full() else { return };
        // the picture is what the clipboard holds now, not an object copied before
        self.clip = None;
        let data = arboard::ImageData { width: img.width() as usize, height: img.height() as usize, bytes: img.into_raw().into() };
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        match self.clipboard.as_mut().map(|c| c.set_image(data)) {
            Some(Ok(())) => self.show_toast(tr("Image Copied")),
            Some(Err(e)) => self.show_toast(trf("Copy failed: {}", &[&e])),
            None => self.show_toast(tr("Clipboard isn't available")),
        }
    }

    /// Ctrl+V. An object copied here with Ctrl+C is laid on the sheet again; otherwise the
    /// picture on the clipboard is laid over the open one as an object, or with nothing open
    /// yet, it is opened.
    fn paste(&mut self) -> bool {
        if self.base.is_some() && self.paste_object() {
            return true;
        }
        self.paste_picture(self.base.is_some())
    }

    /// Ctrl+Shift+V: the picture on the clipboard is opened in place of the open one.
    fn paste_as_new(&mut self) -> bool {
        self.paste_picture(false)
    }

    /// Takes the picture on the clipboard, or the picture file whose path is there.
    fn paste_picture(&mut self, as_object: bool) -> bool {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        let Some(cb) = self.clipboard.as_mut() else { return false };
        if let Ok(img) = cb.get_image() {
            if let Some(rgba) = RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned()) {
                if as_object {
                    self.insert_picture(rgba);
                } else {
                    self.set_image(rgba, tr("Pasted Image").into(), tr("Clipboard").into(), None, true);
                }
                return true;
            }
        }
        if let Ok(t) = cb.get_text() {
            let t = t.trim().trim_start_matches("file://").to_string();
            let p = PathBuf::from(&t);
            if p.is_file() {
                if !as_object {
                    self.open_path(&p);
                } else {
                    match image::open(&p) {
                        Ok(i) => self.insert_picture(i.to_rgba8()),
                        Err(e) => self.show_toast(trf("Couldn't open the image: {}", &[&e])),
                    }
                }
                return true;
            }
        }
        self.show_toast(tr("No image in the clipboard"));
        false
    }

    fn save_as(&mut self) {
        let Some(img) = self.render_full() else { return };
        // the chosen format first: the save dialog offers the first filter
        let format = self.prefs.format;
        let mut dlg = rfd::FileDialog::new().set_file_name(trf("{} (Edit).{}", &[&if self.file_name.is_empty() { "Image" } else { &self.file_name }, &format.ext()]));
        let filters = [(preferences::Format::Png, tr("PNG image"), &["png"][..]), (preferences::Format::Jpeg, tr("JPEG image"), &["jpg", "jpeg"][..]), (preferences::Format::Webp, tr("WebP image"), &["webp"][..])];
        for (f, name, exts) in filters.iter().filter(|f| f.0 == format).chain(filters.iter().filter(|f| f.0 != format)) {
            let _ = f;
            dlg = dlg.add_filter(*name, exts);
        }
        // a picture opened from a file is saved next to it; a screenshot or a pasted one in
        // the folder chosen in Preferences
        if let Some(d) = self.file_dir.as_ref().or(self.prefs.save_dir.as_ref()) {
            dlg = dlg.set_directory(d);
        }
        let Some(path) = dlg.save_file() else { return };
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let res = match ext.as_str() {
            "jpg" | "jpeg" => {
                let mut flat = image::RgbImage::new(img.width(), img.height());
                for (d, s) in flat.pixels_mut().zip(img.pixels()) {
                    let a = s[3] as f32 / 255.0;
                    for k in 0..3 {
                        d[k] = (s[k] as f32 * a + 255.0 * (1.0 - a)).round() as u8;
                    }
                }
                std::fs::File::create(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|f| image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(f), 90).encode_image(&flat).map_err(|e| e.to_string()))
            }
            "webp" => img.save_with_format(&path, image::ImageFormat::WebP).map_err(|e| e.to_string()),
            _ => {
                let p = if ext == "png" { path.clone() } else { path.with_extension("png") };
                img.save_with_format(&p, image::ImageFormat::Png).map_err(|e| e.to_string())
            }
        };
        match res {
            Ok(()) => self.show_toast(tr("Image Saved")),
            Err(e) => self.show_toast(trf("Save failed: {}", &[&e])),
        }
    }

    fn share(&mut self) {
        let Some(img) = self.render_full() else { return };
        let p = std::env::temp_dir().join(format!("{}-share-{}.png", APP_NAME.to_lowercase(), std::process::id()));
        if let Err(e) = img.save(&p) {
            self.show_toast(trf("Couldn't prepare the image: {}", &[&e]));
            return;
        }
        if open_with_system(&p) {
            self.show_toast(tr("Opened in your default app"));
        } else {
            self.show_toast(trf("Saved to {}", &[&p.display()]));
        }
    }

    // ------------------------------------------------------------ history

    /// What would be written of the open picture now, if it is a project. Pictures new to it
    /// are given files.
    fn project_job(&mut self) -> Option<history::Job> {
        use history::{Bg, Blob, Named};
        let root = self.history_root.as_ref()?;
        let base = self.base?;
        let proj = self.project.as_mut()?;
        let mut names: Vec<Named> = Vec::new();
        for s in &self.shapes {
            let Shape::Image { pic, .. } = s else { continue };
            let same = |n: &Named| matches!(&n.blob, Blob::Pic(p) if Arc::ptr_eq(p, pic));
            if names.iter().any(&same) {
                continue;
            }
            let known = proj.names.iter().find(|n| same(n)).map(|n| n.file.clone());
            let fresh = known.is_none();
            let file = known.unwrap_or_else(|| {
                proj.next += 1;
                format!("p{}.png", proj.next - 1)
            });
            names.push(Named { blob: Blob::Pic(pic.clone()), file, fresh });
        }
        // a background of the program's own is kept by its number, the user's own in a file,
        // and that only while it is the background
        let bg = match &self.settings.bg_image {
            Some(img) => match self.bg_presets.iter().position(|p| Arc::ptr_eq(p, img)) {
                Some(i) => Bg::Preset(i),
                None if self.settings.mode == BgMode::Image => {
                    let same = |n: &Named| matches!(&n.blob, Blob::Bg(b) if Arc::ptr_eq(b, img));
                    let known = proj.names.iter().find(|n| same(n)).map(|n| n.file.clone());
                    let fresh = known.is_none();
                    let file = known.unwrap_or_else(|| {
                        proj.next += 1;
                        format!("b{}.png", proj.next - 1)
                    });
                    names.push(Named { blob: Blob::Bg(img.clone()), file: file.clone(), fresh });
                    Bg::File(file)
                }
                None => Bg::Keep,
            },
            None => Bg::Keep,
        };
        // the names are theirs from now on: only this writing puts them over what is there
        proj.names = names.iter().map(|n| Named { fresh: false, ..n.clone() }).collect();
        let doc = history::Doc {
            name: self.file_name.clone(),
            location: self.file_location.clone(),
            dir: self.file_dir.clone(),
            created: proj.created,
            base,
            crop: self.crop,
            sheet: self.sheet,
            shapes: self.shapes.clone(),
            settings: self.settings.clone(),
        };
        let manifest = history::manifest(&doc, &names, &bg);
        Some(history::Job { dir: root.join(&proj.id), id: proj.id.clone(), manifest, names, doc })
    }

    /// Hands the open picture over to be written to the history, if it has changed since it
    /// last was.
    fn save_project(&mut self) {
        self.changed_at = None;
        let Some(job) = self.project_job() else { return };
        let Some(proj) = self.project.as_mut() else { return };
        if proj.saved == job.manifest {
            return;
        }
        proj.saved = job.manifest.clone();
        if let Some(s) = &self.saver {
            s.save(job);
        }
    }

    /// The open picture is about to give way to another: it is written to the history as it
    /// is, and its undo steps are put aside in case it is opened again in this window.
    fn leave_project(&mut self) {
        self.finish_text();
        self.save_project();
        let (undo, redo) = (std::mem::take(&mut self.undo), std::mem::take(&mut self.redo));
        if let Some(p) = self.project.take() {
            self.undo_stash.retain(|s| s.0 != p.id);
            if !undo.is_empty() || !redo.is_empty() {
                self.undo_stash.push((p.id, undo, redo));
                if self.undo_stash.len() > 4 {
                    self.undo_stash.remove(0);
                }
            }
        }
    }

    /// Opens a project of the history in place of the open picture.
    fn open_project(&mut self, id: &str) {
        let Some(root) = self.history_root.clone() else { return };
        let watching = self.video.open();
        let aside = self.video_doc.as_ref().and_then(|d| d.1.project.as_ref()).is_some_and(|p| p.id == id);
        if self.open_ids().contains(&id) && !(watching && aside) {
            return;
        }
        // what is on its way to the folder gets there first: it may be this very project
        self.finish_text();
        if watching {
            // what is drawn over the recording goes to it before it leaves the window
            self.video_frame();
            if aside {
                // the picture that was put aside for the recording comes back as it was
                self.leave_video();
                return;
            }
        }
        self.save_project();
        if let Some(s) = &self.saver {
            s.flush();
        }
        // a recording is opened from its file, and what was done to it is done to it again
        // once it is on the screen
        if let Some((path, _)) = history::recording(&root, id) {
            if !crate::video_view::AVAILABLE {
                self.show_toast(tr("Recordings cannot be opened in this version of the program"));
            } else if !path.is_file() {
                // its name is enough: the whole way to it does not fit in a line
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.show_toast(trf("The recording is not where it was: {}", &[&name]));
            } else {
                self.film_wanted = Some((path.clone(), id.to_string()));
                self.to_watch = Some(path);
            }
            return;
        }
        let history::Loaded { doc, names, bg, next } = match history::load(&root, id, &self.settings) {
            Ok(l) => l,
            Err(e) => return self.show_toast(trf("Couldn't open the picture from the history: {}", &[&e])),
        };
        if watching {
            self.leave_video();
        }
        self.leave_project();
        self.base = Some(doc.base);
        self.shapes = doc.shapes;
        self.crop = doc.crop;
        self.sheet = doc.sheet;
        self.file_name = doc.name;
        self.file_location = doc.location;
        self.file_dir = doc.dir;
        self.settings = doc.settings;
        if let history::Bg::Preset(i) = bg {
            if let Some(p) = self.bg_presets.get(i) {
                self.settings.bg_image = Some(p.clone());
            }
        }
        self.bg_preview_tex = None;
        self.fresh_censor = None;
        self.crop_mode = None;
        self.obj_crop = None;
        self.cut = None;
        self.drag = None;
        self.selected = None;
        self.editing_text = None;
        self.pop = None;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.dirty = true;
        self.project = Some(Project { id: id.to_string(), created: doc.created, names, next, saved: String::new() });
        // as it is in its folder: it is written again only once it is changed
        if let (Some(job), Some(p)) = (self.project_job(), self.project.as_mut()) {
            p.saved = job.manifest;
        }
        if let Some(i) = self.undo_stash.iter().position(|s| s.0 == id) {
            let (_, undo, redo) = self.undo_stash.remove(i);
            self.undo = undo;
            self.redo = redo;
        }
    }

    /// The recording gives way to a picture: what was done to it is written to its project,
    /// and the picture that was put aside for it is back.
    fn leave_video(&mut self) {
        self.video.close();
        self.film_keep(false);
        self.film = None;
        self.video_left();
        if self.crop_mode.take().is_some() {
            self.dirty = true;
        }
    }

    /// The projects this window has open: the picture, or the recording and the picture that
    /// was put aside for it.
    fn open_ids(&self) -> Vec<&str> {
        let aside = self.video_doc.as_ref().and_then(|d| d.1.project.as_ref());
        [self.project.as_ref().map(|p| p.id.as_str()), self.film.as_ref().map(|f| f.id.as_str()), aside.map(|p| p.id.as_str())].into_iter().flatten().collect()
    }

    /// The recording that has come on the screen is a project of the history: the one it
    /// was opened from, or the one its file has already, or a new one. What the project says
    /// was done to the recording is done to it again.
    fn film_attach(&mut self) {
        self.film = None;
        let wanted = self.film_wanted.take();
        let (Some(root), Some(path)) = (self.history_root.clone(), self.video.path().map(|p| p.to_path_buf())) else { return };
        let known = wanted.filter(|(of, _)| *of == path).map(|(_, id)| id).or_else(|| history::recording_of(&root, &path));
        // the voices said anew over the recording are kept in its project
        let id = known.clone().unwrap_or_else(|| history::new_id(history::now()));
        self.video.set_home(Some(root.join(&id)));
        if let Some((_, manifest)) = known.and_then(|id| history::recording(&root, &id)) {
            self.video.restore(&manifest);
        }
        let thumbed = history::has_thumb(&root, &id);
        self.film = Some(Film { id, serial: self.video.serial(), thumbed });
    }

    /// A recording that has just been made is in the history at once, as a picture that is
    /// taken is: its project says where the file lies and nothing else yet.
    fn film_made(&mut self, path: &std::path::Path) {
        // its project is there since it began, when its file lies in the history
        let coming = self.film_coming.take_if(|(_, of)| of == path || of.parent() == path.parent()).map(|(id, _)| id);
        let (Some(root), Some(saver)) = (self.history_root.as_ref(), self.saver.as_ref()) else { return };
        if coming.is_none() && history::recording_of(root, path).is_some() {
            return;
        }
        let id = coming.unwrap_or_else(|| history::new_id(history::now()));
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let thumb = crate::video_view::first_picture(path).map(|img| history::small_of(&img));
        saver.keep(history::Reel { dir: root.join(&id), id, manifest: Some(history::reel_manifest(&name, path, "null")), thumb });
        // it is found by its file from here on: opened at once, it is this project
        saver.flush();
    }

    /// Hands what was done to the recording over to be written to its project: what has
    /// changed (`ready`: nothing is being changed just now), and what the recording that
    /// has just left the window had not handed over yet.
    fn film_keep(&mut self, ready: bool) {
        let parting = self.video.parting();
        let (Some(film), Some(root), Some(saver)) = (self.film.as_mut(), self.history_root.as_ref(), self.saver.as_ref()) else { return };
        let reel = |manifest, thumb| history::Reel { dir: root.join(&film.id), id: film.id.clone(), manifest, thumb };
        if let Some((_, manifest)) = parting.filter(|(serial, _)| *serial == film.serial) {
            saver.keep(reel(Some(manifest), None));
        }
        if !ready || self.video.serial() != film.serial {
            return;
        }
        let manifest = self.video.kept();
        // the small picture is the first picture of the recording that comes
        let thumb = if film.thumbed { None } else { self.video.small().map(|img| history::small_of(&img)) };
        if manifest.is_some() || thumb.is_some() {
            saver.keep(reel(manifest, thumb.clone()));
            film.thumbed |= thumb.is_some();
        }
    }

    /// Reads the list of the history anew; the oldest projects beyond those kept are deleted.
    fn refresh_history(&mut self) {
        let Some(root) = &self.history_root else { return };
        let mut list = history::list(root);
        if list.len() > history::KEEP {
            history::prune(root, history::KEEP, &self.open_ids());
            list = history::list(root);
        }
        self.cards.retain(|id, _| list.iter().any(|e| &e.id == id));
        self.history = list;
    }

    /// Writes the open picture to the history a moment after it was last changed, and takes
    /// in what has been written.
    fn history_tick(&mut self, ctx: &egui::Context) {
        const WAIT: std::time::Duration = std::time::Duration::from_millis(800);
        if let Some(t) = self.changed_at {
            if self.project.is_none() {
                self.changed_at = None;
            } else if t.elapsed() >= WAIT && self.drag.is_none() && !ctx.input(|i| i.pointer.any_down()) {
                self.save_project();
            } else {
                ctx.request_repaint_after(WAIT.saturating_sub(t.elapsed()).max(std::time::Duration::from_millis(50)));
            }
        }
        // what is done to a recording is written as soon as the pointer has let go of it
        self.film_keep(self.drag.is_none() && !ctx.input(|i| i.pointer.any_down()));
        // other windows write to the history too: coming back to this one shows what they did
        let focused = ctx.input(|i| i.focused);
        let back = focused && !self.was_focused;
        self.was_focused = focused;
        let done = self.saver.as_ref().map(|s| s.finished()).unwrap_or_default();
        for (id, result) in &done {
            self.cards.remove(id);
            match result {
                Ok(()) => self.history_failed = false,
                Err(e) if !self.history_failed => {
                    self.history_failed = true;
                    self.show_toast(trf("Couldn't save to the history: {}", &[e]));
                }
                Err(_) => {}
            }
        }
        if back {
            self.cards.clear();
        }
        if back || !done.is_empty() {
            self.refresh_history();
        }
    }

    /// Deletes a project from the history, or all of them. The open picture stays in the
    /// window, but is no longer a project if it was among them.
    fn delete_from_history(&mut self, id: Option<&str>) {
        let Some(root) = self.history_root.clone() else { return };
        if id.is_none_or(|id| self.project.as_ref().is_some_and(|p| p.id == id)) {
            self.project = None;
            self.changed_at = None;
        }
        if id.is_none_or(|id| self.film.as_ref().is_some_and(|f| f.id == id)) {
            self.film = None;
        }
        // the picture put aside for a recording is not written back either
        if let Some((_, aside)) = self.video_doc.as_mut() {
            if id.is_none_or(|id| aside.project.as_ref().is_some_and(|p| p.id == id)) {
                aside.project = None;
            }
        }
        // what is on its way to the folder gets there first, or it would come back
        if let Some(s) = &self.saver {
            s.flush();
        }
        match id {
            Some(id) => {
                history::remove(&root, id);
                self.undo_stash.retain(|s| s.0 != id);
            }
            None => {
                history::clear(&root);
                self.undo_stash.clear();
            }
        }
        self.refresh_history();
    }

    fn open_history(&mut self) {
        // a recording does not play on behind the window
        self.video.pause();
        self.refresh_history();
        self.history_win.open = true;
        self.history_win.confirm = None;
        self.pop = None;
    }

    fn close_history(&mut self) {
        self.history_win.open = false;
        self.history_win.confirm = None;
        // the small pictures of the whole history are not kept in memory for the side panel
        let recent: Vec<&str> = self.history.iter().take(history::RECENT).map(|e| e.id.as_str()).collect();
        self.cards.retain(|id, _| recent.contains(&id.as_str()));
    }

    /// The name and the small picture of a project, read the first time it is shown.
    fn history_card(&mut self, ctx: &egui::Context, id: &str) -> (String, Option<(egui::TextureId, Vec2)>, bool) {
        if !self.cards.contains_key(id) {
            let Some(root) = &self.history_root else { return Default::default() };
            let name = history::name(root, id).unwrap_or_default();
            let tex = history::thumb(root, id).map(|img| {
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                ctx.load_texture(format!("history-{id}"), ci, egui::TextureOptions::LINEAR)
            });
            let film = history::recording(root, id).is_some();
            self.cards.insert(id.to_string(), Card { name, tex, film });
        }
        let card = &self.cards[id];
        (card.name.clone(), card.tex.as_ref().map(|t| (t.id(), t.resolution_vec2())), card.film)
    }

    // ------------------------------------------------------------ text extraction

    fn refresh_installed(&mut self) {
        self.installed = self.tessdata.as_deref().map(models::installed_in).unwrap_or_default();
    }

    /// The chosen languages that have a model on disk.
    fn active_langs(&self) -> Vec<&'static str> {
        self.ocr_langs.iter().copied().filter(|c| self.installed.contains(c)).collect()
    }

    fn save_langs(&mut self) {
        if let Err(e) = models::save_languages(&self.ocr_langs) {
            self.show_toast(trf("Couldn't remember the languages: {}", &[&e]));
        }
    }

    fn open_models(&mut self, notice: Option<String>) {
        self.refresh_installed();
        self.pop = None;
        self.models_win = ModelsWin { open: true, query: String::new(), notice, focus_search: true };
    }

    fn extract_text(&mut self, ctx: &egui::Context) {
        if self.base.is_none() {
            return;
        }
        self.refresh_installed();
        let Some(dir) = self.tessdata.clone() else {
            self.dialog = Some(Dialog::Ocr { view: OcrView::Failed(tr("This system gives the app no folder of its own to keep language models in, so text can't be extracted.").into()), langs: String::new() });
            return;
        };
        if self.installed.is_empty() {
            self.open_models(Some(tr("Text extraction reads a picture with a language model, and none is on this computer yet. Download the languages you need below.").into()));
            return;
        }
        let langs = self.active_langs();
        if langs.is_empty() {
            self.open_models(Some(tr("No language is ticked. Tick the languages the text is written in.").into()));
            return;
        }
        // the pictures alone, as they lie on the sheet: what is drawn over them would only
        // get in the way of reading
        let pictures: Vec<Shape> = self.shapes.iter().filter(|s| matches!(s, Shape::Image { .. })).cloned().collect();
        let (frame, sheet) = (self.frame(), self.sheet);
        let (tx, rx) = mpsc::channel();
        self.ocr_rx = Some(rx);
        let names = langs.iter().filter_map(|c| models::find(c)).map(|m| tr(m.name)).collect::<Vec<_>>().join(", ");
        self.dialog = Some(Dialog::Ocr { view: OcrView::Running, langs: names });
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let result = ocr::recognize(&from_pixmap(annotate(&pictures, frame, sheet)), &dir, &langs);
            let _ = tx.send(result);
            ctx2.request_repaint();
        });
    }

    fn start_download(&mut self, code: &'static str, ctx: &egui::Context) {
        let (Some(model), Some(dir)) = (models::find(code), self.tessdata.clone()) else { return };
        if self.downloads.iter().any(|d| d.code == code) {
            return;
        }
        let progress = Arc::new(models::Progress::default());
        let (tx, rx) = mpsc::channel();
        self.downloads.push(Download { code, progress: progress.clone(), rx });
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(models::download_model(model, &dir, &progress));
            ctx2.request_repaint();
        });
    }

    fn delete_model(&mut self, code: &'static str) {
        let Some(dir) = self.tessdata.clone() else { return };
        let name = models::find(code).map_or(code, |m| tr(m.name));
        match models::remove_model(&dir, code) {
            Ok(()) => {
                if self.ocr_langs.contains(&code) {
                    self.ocr_langs.retain(|c| *c != code);
                    self.save_langs();
                }
                self.show_toast(trf("{} model deleted", &[&name]));
            }
            Err(e) => self.models_win.notice = Some(trf("Couldn't delete the {} model: {}", &[&name, &e])),
        }
        self.refresh_installed();
    }

    /// Takes in what the background threads have finished: downloads and recognition.
    fn poll_background(&mut self, ctx: &egui::Context) {
        let mut finished = Vec::new();
        self.downloads.retain(|d| match d.rx.try_recv() {
            Ok(r) => {
                finished.push((d.code, r));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => {
                finished.push((d.code, Err(models::DownloadError::Network("the download stopped".into()))));
                false
            }
        });
        for (code, result) in finished {
            let name = models::find(code).map_or(code, |m| tr(m.name));
            match result {
                Ok(()) => {
                    // A language that was just downloaded is one the user wants to read.
                    if !self.ocr_langs.contains(&code) {
                        self.ocr_langs.push(code);
                        self.save_langs();
                    }
                    self.refresh_installed();
                    self.show_toast(trf("{} model installed", &[&name]));
                }
                Err(models::DownloadError::Cancelled) => {}
                Err(e) => {
                    let msg = format!("{name}: {}", e.message());
                    if self.models_win.open {
                        self.models_win.notice = Some(msg);
                    } else {
                        self.show_toast(msg);
                    }
                }
            }
        }
        if let Some(rx) = &self.ocr_rx {
            let result = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(tr("Recognition stopped unexpectedly.").into())),
            };
            if let Some(result) = result {
                self.ocr_rx = None;
                // The answer belongs to the dialog that is waiting for it; if that was closed, it is dropped.
                if let Some(Dialog::Ocr { view, .. }) = &mut self.dialog {
                    if matches!(view, OcrView::Running) {
                        *view = match result {
                            Ok(t) if t.is_empty() => OcrView::Nothing,
                            Ok(t) => OcrView::Text(t),
                            Err(e) => OcrView::Failed(e),
                        };
                    }
                }
            }
        }
        self.demo_ocr_step(ctx);
        if self.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Whether a download or a recognition is running.
    fn busy(&self) -> bool {
        // a countdown is waited for to its end, but not the long one that only shows itself
        self.countdown.as_ref().is_some_and(|c| c.at.saturating_duration_since(std::time::Instant::now()).as_secs() < 60) || self.rec.busy() || self.video.busy() || self.to_watch.is_some() || !self.downloads.is_empty() || self.ocr_rx.is_some() || self.demo_ocr.as_ref().is_some_and(|d| !d.started)
    }

    fn demo_ocr_step(&mut self, ctx: &egui::Context) {
        let Some(demo) = &self.demo_ocr else { return };
        if demo.started || self.frame_no < 5 {
            return;
        }
        if !self.downloads.is_empty() {
            return;
        }
        let missing: Vec<&'static str> = demo.langs.iter().copied().filter(|c| !self.installed.contains(c)).collect();
        if !missing.is_empty() {
            if demo.asked_for_models {
                // a download failed: leave the window as it is, with the reason on it
                self.demo_ocr = None;
                return;
            }
            self.open_models(None);
            for code in missing {
                self.start_download(code, ctx);
            }
            if let Some(d) = &mut self.demo_ocr {
                d.asked_for_models = true;
            }
            return;
        }
        self.models_win.open = false;
        if let Some(d) = &mut self.demo_ocr {
            d.started = true;
        }
        self.extract_text(ctx);
    }

    /// Cloaks the window while it changes size for the picker or back, to be uncloaked once it
    /// has drawn itself at the new size: the frame after next, as the next may still be the
    /// old picture.
    fn cloak_for_change(&mut self, cover: (i32, i32), to_cover: bool) {
        if let Some(h) = self.win {
            cover::cloak(h, true);
            let until = std::time::Instant::now() + std::time::Duration::from_millis(700);
            self.uncloak = Some(Uncloak { cover, to_cover, since: None, until });
        }
    }

    /// Uncloaks the window two whole frames, and no less than a few hundredths of a second,
    /// after it was first seen at its new size: the frame on which the size arrives may still
    /// be drawn at the old one, and what is drawn reaches the screen a frame or two later.
    fn uncloak_when_drawn(&mut self, ctx: &egui::Context) {
        let Some(u) = &mut self.uncloak else { return };
        let frame = ctx.cumulative_frame_nr();
        let size = ctx.input(|i| {
            let v = i.viewport();
            let ppp = v.native_pixels_per_point.unwrap_or(1.0);
            v.outer_rect.map(|r| ((r.width() * ppp).round() as i32, (r.height() * ppp).round() as i32))
        });
        let at_cover = size.is_some_and(|(w, h)| (w - u.cover.0).abs() <= 16 && (h - u.cover.1).abs() <= 16);
        if u.since.is_none() && size.is_some() && at_cover == u.to_cover {
            u.since = Some((frame, std::time::Instant::now()));
        }
        let drawn = u.since.is_some_and(|(f, t)| frame >= f + 2 && t.elapsed() >= std::time::Duration::from_millis(40));
        if drawn || std::time::Instant::now() >= u.until {
            self.uncloak = None;
            if let Some(h) = self.win {
                cover::cloak(h, false);
            }
        } else {
            ctx.request_repaint();
        }
    }

    /// The middle of the window in physical pixels of the screen: the picker starts on the
    /// monitor it is on. A window that was never shown leaves it to the mouse pointer, and so
    /// does macOS, where only one monitor is taken: with the shortcut of the whole system that
    /// is to be the one the user works on, wherever the window is.
    fn window_middle(&self, ctx: &egui::Context) -> Option<(i32, i32)> {
        if self.capture_only || cfg!(target_os = "macos") {
            return None;
        }
        ctx.input(|i| {
            let v = i.viewport();
            let ppp = v.native_pixels_per_point.unwrap_or(1.0);
            v.outer_rect.map(|r| ((r.center().x * ppp) as i32, (r.center().y * ppp) as i32))
        })
    }

    /// Records the screen into a video file, named by the time it was started at.
    /// Puts the open picture aside for a recording.
    fn put_aside(&mut self) -> Aside {
        self.finish_text();
        // the picture is in the history as it is now: nothing that is drawn over the
        // recording is to get there
        self.save_project();
        Aside {
            base: self.base.take(),
            shapes: std::mem::take(&mut self.shapes),
            crop: self.crop.take(),
            sheet: self.sheet,
            settings: self.settings.clone(),
            undo: std::mem::take(&mut self.undo),
            redo: std::mem::take(&mut self.redo),
            project: self.project.take(),
            zoom: self.zoom,
            pan: self.pan,
        }
    }

    /// Nothing is begun on the sheet: no shape is held, chosen or being written.
    fn let_go(&mut self) {
        self.selected = None;
        self.editing_text = None;
        self.fresh_censor = None;
        self.drag = None;
        self.stroke_done.clear();
    }

    /// The recording is gone: the picture that was put aside for it is back.
    fn video_left(&mut self) {
        let Some((_, aside)) = self.video_doc.take() else { return };
        self.let_go();
        self.base = aside.base;
        self.shapes = aside.shapes;
        self.crop = aside.crop;
        self.sheet = aside.sheet;
        self.settings = aside.settings;
        self.undo = aside.undo;
        self.redo = aside.redo;
        self.project = aside.project;
        self.zoom = aside.zoom;
        self.pan = aside.pan;
        self.pop = None;
        self.dropper = false;
        self.dirty = true;
    }

    /// Once a frame while a recording is on the screen: the editor holds a clear sheet of the
    /// recording's size, and on it the shapes of the note that is shown at this time. What
    /// was changed on the sheet goes to the recording, and the shapes of another note come
    /// when the recording has gone on to it.
    fn video_frame(&mut self) {
        if !self.video.open() {
            // what was done to it last gets to its project first
            self.film_keep(false);
            self.film = None;
            self.video_left();
            return;
        }
        let serial = self.video.serial();
        if self.video_doc.as_ref().map(|d| d.0) != Some(serial) {
            // another recording than a frame ago, or the first: a new sheet
            let aside = match self.video_doc.take() {
                Some((_, aside)) => aside,
                None => self.put_aside(),
            };
            let [w, h] = self.video.size().unwrap_or([2, 2]);
            self.let_go();
            self.base = Some([w.max(1), h.max(1)]);
            self.shapes.clear();
            self.crop = None;
            self.sheet = Color32::TRANSPARENT;
            // the sheet is shown and written as it is, with nothing around it
            self.settings = Settings { mode: BgMode::None, auto_balance: false, ..Settings::default() };
            self.undo.clear();
            self.redo.clear();
            self.crop_mode = None;
            self.obj_crop = None;
            self.cut = None;
            self.pop = None;
            self.dropper = false;
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
            // this one works on the picture under it, which the sheet does not have
            if self.tool == Tool::Heal {
                self.tool = Tool::Select;
            }
            self.dirty = true;
            self.video_doc = Some((serial, aside));
            // the recording before this one is written as it was left, and this one is as
            // its project in the history says
            self.film_keep(false);
            self.film_attach();
        }
        if self.video.leaving() {
            // what is begun is finished on the note it was begun on
            self.finish_text();
            self.drag = None;
            self.stroke_done.clear();
        }
        // the steps back are the recording's: it has parts to go back on as well
        let steps: Vec<Vec<Shape>> = self.undo.drain(..).map(|s| s.shapes).collect();
        self.redo.clear();
        let given = self.video.exchange(steps, &mut self.shapes, &mut self.selected, self.dirty);
        if given {
            // the shape that was chosen stays so where it is still on the screen
            let chosen = self.selected;
            self.let_go();
            self.selected = chosen;
            self.dirty = true;
        }
        // the frame of the sheet is the frame that is kept of the pictures: set here, it is
        // the recording's from then on, and comes back from it after a step back
        if self.video.crop(&mut self.crop) {
            if self.crop_mode.take().is_some() {
                self.toggle_crop();
            }
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
            self.dirty = true;
        }
        // nothing is set while the recording is being written
        if self.video.locked() && self.crop_mode.take().is_some() {
            self.dirty = true;
        }
        self.video.framing(self.crop_mode.is_some());
    }

    /// The keys while a window of the program is over a recording: Esc closes the window
    /// (in the History window its question first), Ctrl+H the History window. Nothing else
    /// is done here, and the recording under the window is told to leave the keys alone.
    fn keys_over_video(&mut self, ctx: &egui::Context) {
        let typing = ctx.text_edit_focused();
        let (esc, again) = ctx.input_mut(|i| (i.key_pressed(Key::Escape), i.consume_key(egui::Modifiers::COMMAND, HISTORY_KEY)));
        if again && !typing && self.history_win.open {
            return self.close_history();
        }
        if !esc {
            return;
        }
        if typing {
            // a field that is written in gives up the keys first, by itself
            if self.models_win.open {
                self.models_win.open = false;
            }
        } else if self.dialog.is_some() {
            self.close_dialog();
        } else if self.models_win.open {
            self.models_win.open = false;
        } else if self.history_win.open {
            if self.history_win.confirm.take().is_none() {
                self.close_history();
            }
        } else if self.snippet.open {
            self.snippet.open = false;
        }
    }

    /// The keys of the tools while a recording is on the screen. They are looked at before
    /// the recording looks at the keys, and those that are used here are not left for it.
    /// The letters S, O and I are the recording's (cut here, end here, start here), so the
    /// tools they choose for a picture are chosen with their numbers.
    fn video_keys(&mut self, ctx: &egui::Context) {
        let (plain, command) = (egui::Modifiers::NONE, egui::Modifiers::COMMAND);
        let take = |mods: egui::Modifiers, key: Key| ctx.input_mut(|i| i.consume_key(mods, key));
        // Esc ends the text that is being written, and nothing of the recording's (the field
        // it is written in has let go of the keys by the time Esc is seen here)
        if self.editing_text.is_some() && take(plain, Key::Escape) {
            self.finish_text();
        }
        if ctx.text_edit_focused() || self.video.locked() {
            return;
        }
        // while the frame is being set, Enter takes it and Esc leaves it as it was; the
        // other keys wait
        if self.crop_mode.is_some() {
            if take(plain, Key::Enter) {
                self.apply_crop();
            } else if take(plain, Key::Escape) {
                self.toggle_crop();
            }
            return;
        }
        if take(command, HISTORY_KEY) {
            return self.open_history();
        }
        // what the panel and its menu offer beside a recording has its keys here too
        if take(command, Key::O) {
            return self.open_dialog();
        }
        if take(command, Key::A) {
            return self.start_capture(ctx);
        }
        if take(command, Key::Comma) {
            self.prefs_win.open = true;
            return;
        }
        if take(command, Key::D) {
            self.duplicate_selected();
        }
        for (key, front) in [(Key::CloseBracket, true), (Key::OpenBracket, false)] {
            if take(command, key) {
                self.restack_selected(front);
            }
        }
        for (key, by) in [(Key::Plus, 1.2), (Key::Equals, 1.2), (Key::Minus, 0.8)] {
            if take(command, key) {
                self.zoom_by(by);
            }
        }
        if take(command, Key::Num0) {
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
        }
        // Esc gives up what the tools have open before the recording gives up anything
        if (self.dropper || self.pop.is_some() || self.selected.is_some()) && take(plain, Key::Escape) {
            if self.dropper {
                self.dropper = false;
            } else if self.pop.is_some() {
                self.pop = None;
            } else {
                self.selected = None;
            }
        }
        // a shape that is selected goes before a part or a note that is chosen
        if self.selected.is_some() && (take(plain, Key::Delete) | take(plain, Key::Backspace)) {
            self.delete_selected();
        }
        for (key, step) in [(Key::CloseBracket, 1.0), (Key::OpenBracket, -1.0)] {
            if !matches!(self.tool, Tool::Select | Tool::Text) && take(plain, key) {
                let s = &mut self.tool_size[self.tool as usize];
                *s = (s.round() + step).clamp(SIZE_MIN, SIZE_MAX);
                self.restroke();
            }
        }
        let tools: [(&[Key], Tool); 10] = [
            (&[Key::Num0], Tool::Select),
            (&[Key::Num1, Key::P, Key::D], Tool::Pen),
            (&[Key::Num2, Key::T], Tool::Text),
            (&[Key::Num3, Key::L], Tool::Line),
            (&[Key::Num4, Key::A], Tool::Arrow),
            (&[Key::Num5, Key::R], Tool::Rect),
            (&[Key::Num6], Tool::Oval),
            (&[Key::Num7, Key::H], Tool::Highlighter),
            (&[Key::Num8], Tool::Censor),
            (&[Key::Num9, Key::N], Tool::Number),
        ];
        for (keys, tool) in tools {
            if keys.iter().any(|key| take(plain, *key)) {
                self.set_tool(tool);
            }
        }
        // an object is copied and laid on the sheet again; a picture from the clipboard is not
        for ev in ctx.input(|i| i.events.clone()) {
            match ev {
                egui::Event::Copy => {
                    self.copy_selected();
                }
                egui::Event::Paste(_) | egui::Event::PasteImage(_) => {
                    self.paste_object();
                }
                _ => {}
            }
        }
    }

    fn start_recording(&mut self, ctx: &egui::Context) {
        if self.countdown.is_some() || self.capture_rx.is_some() || self.picker.is_some() || self.video.locked() || self.rec.open() {
            return;
        }
        self.pop = None;
        self.video.pause();
        let name = trf("Recording {}", &[&clock_now()]);
        // the recording is kept as a screenshot is: its file lies in the folder of a project
        // of the history, made for it; with no history it goes to the folder for videos
        let coming = self.history_root.as_ref().filter(|_| self.saver.is_some()).map(|root| {
            let id = history::new_id(history::now());
            let path = root.join(&id).join(format!("{name}.mp4"));
            (id, path)
        });
        let dir = coming.as_ref().and_then(|(_, path)| path.parent());
        let event = self.rec.start(ctx, &name, dir);
        self.film_coming = coming.filter(|_| self.rec.open());
        if let Some(event) = event {
            self.record_event(ctx, event);
        }
    }

    /// The recording that was started is being made now: its project is in the history from
    /// here on, so that a recording cut short by a crash is found there.
    fn film_begun(&mut self) {
        let (Some((id, path)), Some(root), Some(saver)) = (self.film_coming.as_ref(), self.history_root.as_ref(), self.saver.as_ref()) else { return };
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        saver.keep(history::Reel { dir: root.join(id), id: id.clone(), manifest: Some(history::reel_manifest(&name, path, "null")), thumb: None });
    }

    /// The recording that was started came to nothing (it was called off, or failed): its
    /// project goes, with what there is of its file.
    fn film_dropped(&mut self) {
        let (Some((id, _)), Some(root)) = (self.film_coming.take(), self.history_root.clone()) else { return };
        if let Some(s) = &self.saver {
            s.flush();
        }
        history::remove(&root, &id);
        self.refresh_history();
    }

    fn record_event(&mut self, ctx: &egui::Context, event: crate::record_view::Event) {
        use crate::record_view::Event;
        match event {
            Event::Toast(t) => self.show_toast(t),
            Event::Play(path) => self.to_watch = Some(path),
            Event::Made(path) => self.film_made(&path),
            Event::StepAside => {
                self.film_begun();
                // Windows: the window is in none of the pictures of the recording, also when
                // it is opened again for its Stop button while a whole screen is recorded
                if let Some(h) = self.win {
                    cover::hide_from_capture(h, true);
                }
                // a run that takes a picture of the window keeps it where it is, unless it
                // is told to check just this (`SKRINCHIK_STEP_ASIDE`)
                if self.shot.is_none() || std::env::var_os("SKRINCHIK_STEP_ASIDE").is_some() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            }
            Event::ComeBack => {
                // a recording that was made has said so by now
                self.film_dropped();
                self.coming_back = true;
                if let Some(h) = self.win {
                    cover::hide_from_capture(h, false);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.request_repaint();
            }
        }
    }

    /// What the window of a recording being watched asks for.
    fn video_event(&mut self, ctx: &egui::Context, event: Option<crate::video_view::Event>) {
        use crate::video_view::Event;
        match event {
            // where what is left of the recording goes is asked as it is for a picture
            Some(Event::SaveAs { name, dir, export }) => {
                // a run that takes a picture of the window has nobody to answer: it is told
                // the file with `SKRINCHIK_SAVE_AS`
                let told = std::env::var_os("SKRINCHIK_SAVE_AS").map(PathBuf::from);
                let chosen = told.or_else(|| {
                    let gif = matches!(export, Some(crate::video_view::Export::Gif(_)));
                    let (kind, ends) = if gif { (tr("GIF image"), "gif") } else { (tr("MP4 video"), "mp4") };
                    let mut dlg = rfd::FileDialog::new().set_file_name(name).add_filter(kind, &[ends]);
                    if let Some(d) = &dir {
                        dlg = dlg.set_directory(d);
                    }
                    dlg.save_file()
                });
                if let Some(path) = chosen {
                    let event = self.video.save_to(ctx, path, export);
                    self.video_event(ctx, event);
                }
            }
            Some(Event::Toast(t)) => self.show_toast(t),
            // the question about the codec; the recording is opened when it is answered
            Some(Event::NeedsCodec) => self.rec.ask_for_codec(),
            Some(Event::ExportMenu) => self.toggle_pop(Pop::Export, self.export_at),
            Some(Event::SpeedMenu(at)) => self.toggle_pop(Pop::Speed, at),
            Some(Event::PointerMenu(at)) => self.toggle_pop(Pop::Pointer, at),
            Some(Event::SoundMenu(at)) => self.toggle_pop(Pop::Sound, at),
            // the frame that is kept of the pictures is set with the frame of the sheet
            Some(Event::Crop) => self.toggle_crop(),
            // a picture of the recording takes its place, as a screenshot would
            Some(Event::Picture { image, name, from }) => self.set_image(image, name, from, None, true),
            None => {}
        }
    }

    fn start_capture(&mut self, ctx: &egui::Context) {
        if self.countdown.is_some() || self.rec.open() || self.video.locked() {
            return;
        }
        self.video.pause();
        let near = self.window_middle(ctx);
        self.capture_near(ctx, near);
    }

    /// Takes the screenshot after `secs` seconds, to give time to open a menu or to point at
    /// something in another window. The window stays as it is meanwhile and shows the seconds
    /// left: it goes out of the picture only when the time has come, as for a screenshot
    /// taken at once.
    fn start_countdown(&mut self, ctx: &egui::Context, secs: u64) {
        if self.capture_rx.is_some() || self.picker.is_some() || self.countdown.is_some() || self.rec.open() || self.video.locked() {
            return;
        }
        self.pop = None;
        self.video.pause();
        let at = std::time::Instant::now() + std::time::Duration::from_secs(secs);
        let off = Arc::new(AtomicBool::new(false));
        self.countdown = Some(Countdown { at, near: self.window_middle(ctx), off: off.clone() });
        // The window is woken to count the seconds and when the time has come: by then it
        // is likely behind another window, where nothing else would make it look at the clock.
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            while !off.load(Ordering::Relaxed) {
                ctx.request_repaint();
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
    }

    fn cancel_countdown(&mut self) {
        if let Some(c) = self.countdown.take() {
            c.off.store(true, Ordering::Relaxed);
        }
    }

    fn capture_near(&mut self, ctx: &egui::Context, near: Option<(i32, i32)>) {
        if self.capture_rx.is_some() || self.picker.is_some() {
            return;
        }
        // a window that was never shown has nothing to wait for; the system leaves a shown
        // one out of the picture and hides it at once where it can, so a short wait is enough
        let settle = if self.capture_only {
            50
        } else if self.win.is_some() {
            200
        } else {
            600
        };
        if let Some(h) = self.win {
            cover::hide_from_capture(h, true);
        }
        let (tx, rx) = mpsc::channel();
        self.capture_rx = Some(rx);
        // Get our own window out of the picture first. Wayland doesn't let a program hide or
        // un-minimise its window, so there the (transparent-capable) window just draws nothing
        // until the capture is done; elsewhere it is hidden and shown again afterwards.
        self.pop = None;
        if !is_wayland() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        self.capture_hidden = true;
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            // let the window manager finish hiding it (and any closing animation)
            std::thread::sleep(std::time::Duration::from_millis(settle));
            let r = capture::capture_screen(near);
            let _ = tx.send(r);
            ctx2.request_repaint();
        });
    }

    /// Puts a picture on the sheet as an object: in the middle of what is shown, at its real
    /// size unless it is larger than the sheet, selected and ready to be moved.
    fn insert_picture(&mut self, img: RgbaImage) {
        if self.base.is_none() || img.width() == 0 || img.height() == 0 {
            return;
        }
        self.finish_text();
        self.leave_obj_crop();
        self.crop_mode = None;
        self.cut = None;
        let pic = Arc::new(Picture::new(img));
        let (pw, ph) = (pic.width() as f32, pic.height() as f32);
        let f = self.frame();
        let [vx, vy, vw, vh] = [f[0] as f32, f[1] as f32, f[2] as f32, f[3] as f32];
        let k = (vw / pw).min(vh / ph).min(1.0);
        let (w, h) = (pw * k, ph * k);
        let a = [(vx + (vw - w) / 2.0).round(), (vy + (vh - h) / 2.0).round()];
        self.push_undo();
        self.shapes.push(Shape::Image { a, b: [a[0] + w, a[1] + h], pic, src: [0.0, 0.0, pw, ph], angle: 0.0 });
        self.tool = Tool::Select;
        self.selected = Some(self.shapes.len() - 1);
        self.dirty = true;
    }

    /// Asks for a picture file and puts it over the screenshot as an object. With no
    /// screenshot open yet there is nothing to put it on, so the file is opened instead.
    fn insert_image_dialog(&mut self) {
        if self.base.is_none() {
            self.open_dialog();
            return;
        }
        let mut dlg = rfd::FileDialog::new().add_filter(tr("Images"), &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff", "ico", "avif"]);
        if let Some(d) = &self.file_dir {
            dlg = dlg.set_directory(d);
        }
        if let Some(p) = dlg.pick_file() {
            match image::open(&p) {
                Ok(i) => self.insert_picture(i.to_rgba8()),
                Err(e) => self.show_toast(trf("Couldn't open the image: {}", &[&e])),
            }
        }
    }

    fn leave_obj_crop(&mut self) {
        if self.obj_crop.take().is_some() {
            self.dirty = true;
        }
    }

    /// Starts cropping the picture object `i`.
    fn begin_obj_crop(&mut self, i: usize) {
        if self.editing_text.is_some() {
            return;
        }
        let Some(Shape::Image { src, .. }) = self.shapes.get(i) else { return };
        let rect = *src;
        self.pop = None;
        self.crop_mode = None;
        self.drag = None;
        self.tool = Tool::Select;
        self.selected = Some(i);
        self.obj_crop = Some(ObjCrop { idx: i, rect, drag: None, tex: None });
        self.dirty = true;
    }

    /// Keeps the framed part of the picture object; what is kept stays where it was.
    fn apply_obj_crop(&mut self) {
        let Some(oc) = self.obj_crop.take() else { return };
        self.dirty = true;
        let Some(Shape::Image { pic, src, .. }) = self.shapes.get(oc.idx) else { return };
        let src = *src;
        let (pw, ph) = (pic.width() as f32, pic.height() as f32);
        let x0 = oc.rect[0].round().clamp(0.0, (pw - 1.0).max(0.0));
        let y0 = oc.rect[1].round().clamp(0.0, (ph - 1.0).max(0.0));
        let new_src = [x0, y0, oc.rect[2].round().clamp(x0 + 1.0, pw.max(x0 + 1.0)), oc.rect[3].round().clamp(y0 + 1.0, ph.max(y0 + 1.0))];
        self.selected = Some(oc.idx);
        if new_src == src {
            return;
        }
        self.push_undo();
        // a turned picture is cropped standing upright; what is kept goes back where it was
        if let Some(s) = self.shapes.get_mut(oc.idx) {
            crop_picture(s, new_src);
        }
    }

    /// The handle of the frame of the shape `i` that is under the pointer, if any: the round
    /// one that turns it, one of the eight of a picture or a text, or an end of a shape drawn
    /// between two points (0 for its first point, 1 for its second).
    fn frame_handle_at(&self, i: usize, p: Pos2) -> Option<u8> {
        let s = self.shapes.get(i)?;
        let (r, angle) = self.frame_on_screen(s);
        if s.turns() && (turn_handle(r, angle) - p).length() <= 10.0 {
            return Some(TURN);
        }
        if matches!(s, Shape::Image { .. } | Shape::Text { .. }) {
            // the frame is caught as the shape sees it, standing upright
            return catch_frame(r, on_screen_turned(p, r.center(), -angle));
        }
        let ends = self.ends_on_screen(s)?;
        (0..2u8).rev().find(|k| (ends[*k as usize] - p).length() < 10.0)
    }

    /// The point that bends the arrow `i` under `p` in the window, as its place among the
    /// points, and whether it is a faint one that makes a new point there. The points that
    /// are already there come first.
    fn bend_handle_at(&self, i: usize, p: Pos2) -> Option<(usize, bool)> {
        let (solid, faint) = self.bend_handles(i)?;
        let near = |q: &Pos2| (*q - p).length() < 9.0;
        solid.iter().position(near).map(|k| (k, false)).or_else(|| faint.iter().position(near).map(|k| (k, true)))
    }

    /// Where the handles that bend the arrow `i` show in the window: its points, and the faint
    /// ones in the middle of each side of the line through its ends and its points, one in
    /// the middle of a straight arrow. A faint handle `k` makes a new point at the place `k`.
    fn bend_handles(&self, i: usize) -> Option<(Vec<Pos2>, Vec<Pos2>)> {
        let Some(Shape::Arrow { a, b, bend, .. }) = self.shapes.get(i) else { return None };
        let all: Vec<P> = [&[*a][..], bend, &[*b]].concat();
        let solid = bend.iter().map(|q| self.to_screen(*q)).collect();
        let faint = all.windows(2).map(|w| self.to_screen([(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0])).collect();
        Some((solid, faint))
    }

    /// The frame of a shape in the window as it stands before it is turned, and its angle. A
    /// picture and a text are framed at their edge, where their handles are caught; the frame
    /// of other shapes stands a little off them.
    fn frame_on_screen(&self, s: &Shape) -> (Rect, f32) {
        let (r, angle) = s.frame();
        let off = if matches!(s, Shape::Image { .. } | Shape::Text { .. }) { 0.0 } else { 3.0 };
        (Rect::from_two_pos(self.to_screen([r[0], r[1]]), self.to_screen([r[2], r[3]])).expand(off), angle)
    }

    /// The two points a shape is drawn between, where they show in the window: turned with
    /// the shape.
    fn ends_on_screen(&self, s: &Shape) -> Option<[Pos2; 2]> {
        let (a, b) = shape_ends(s)?;
        let (r, angle) = s.frame();
        let c = middle(r);
        Some([a, b].map(|e| self.to_screen(turned(e, c, angle))))
    }

    /// Draws the frame of the shape `i` with its handles: the eight of a picture or a text,
    /// the two ends of a shape drawn between two points, or plain corners; and, above the top
    /// edge, the round one that turns it.
    fn paint_frame(&self, painter: &egui::Painter, i: usize, line: f32, knob: f32) {
        let Some(s) = self.shapes.get(i) else { return };
        let (mut r, mut angle) = self.frame_on_screen(s);
        // while it is turned, the frame is the one the handle was caught on, turned by what
        // is shown: a stroke or a line keeps no angle, and its own frame is always upright
        let turning = match &self.drag {
            Some(Drag::Turn { idx, orig, shown, .. }) if *idx == i => Some((orig, *shown)),
            _ => None,
        };
        if let Some((orig, shown)) = turning {
            (r, angle) = (self.frame_on_screen(orig).0, shown);
        }
        let c = r.center();
        let at = |p: Pos2| on_screen_turned(p, c, angle);
        let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(at);
        painter.add(egui::Shape::closed_line(corners.to_vec(), Stroke::new(line, ACCENT)));
        let turn = turn_handle(r, angle);
        if s.turns() {
            painter.line_segment([at(r.center_top()), turn], Stroke::new(line, ACCENT));
        }
        // the squares turn with the frame
        let square = |h: Pos2| {
            let q = [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)].map(|d| on_screen_turned(h + d * knob / 2.0, h, angle));
            painter.add(egui::Shape::convex_polygon(q.to_vec(), Color32::WHITE, Stroke::new(line, ACCENT)));
        };
        if matches!(s, Shape::Image { .. } | Shape::Text { .. }) {
            handle_points([r.left(), r.top(), r.right(), r.bottom()]).iter().for_each(|h| square(at(pos2(h[0], h[1]))));
        } else if let Some(ends) = self.ends_on_screen(s) {
            ends.into_iter().for_each(square);
        } else {
            corners.into_iter().for_each(square);
        }
        if s.turns() {
            painter.circle(turn, knob * 0.65, Color32::WHITE, Stroke::new(line, ACCENT));
        }
        // an arrow is bent by round handles: its points, joined by a faint line to show how
        // they pull it, and fainter ones between them that make new points
        if let (Some((solid, faint)), Some(ends), None) = (self.bend_handles(i), self.ends_on_screen(s), turning) {
            let dim = ACCENT.gamma_multiply(0.4);
            if !solid.is_empty() {
                let through: Vec<Pos2> = [&ends[..1], &solid, &ends[1..]].concat();
                painter.add(egui::Shape::line(through, Stroke::new(1.0, dim)));
            }
            for h in faint {
                painter.circle(h, knob * 0.5, ACCENT.gamma_multiply(0.55), Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.7)));
            }
            for h in solid {
                painter.circle(h, knob * 0.6, ACCENT, Stroke::new(line, Color32::WHITE));
            }
        }
        // while it is turned, the angle is written next to the handle
        if turning.is_some() {
            let g = painter.layout_no_wrap(format!("{angle:.0}°"), bold(13.0), Color32::WHITE);
            let at = turn + vec2(14.0, -g.size().y / 2.0);
            painter.rect_filled(Rect::from_min_size(at, g.size()).expand2(vec2(6.0, 3.0)), CornerRadius::same(6), Color32::from_black_alpha(190));
            painter.galley(at, g, Color32::WHITE);
        }
    }

    /// What a pull on the handle `which` of the shape `idx` starts: a turn for the round
    /// handle, a change of size for the others.
    fn grab(&self, idx: usize, which: u8, pushed: bool) -> Option<Drag> {
        if which != TURN {
            return Some(Drag::Handle { idx, which, pushed });
        }
        let orig = self.shapes.get(idx)?.clone();
        let shown = orig.angle();
        Some(Drag::Turn { idx, orig, shown, pushed })
    }

    fn open_dialog(&mut self) {
        let images = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff", "ico", "avif"];
        let mut dlg = if crate::video_view::AVAILABLE {
            rfd::FileDialog::new().add_filter(tr("Images and Recordings"), &[&images[..], &["mp4"]].concat())
        } else {
            rfd::FileDialog::new().add_filter(tr("Images"), &images)
        };
        if let Some(d) = &self.file_dir {
            dlg = dlg.set_directory(d);
        }
        if let Some(p) = dlg.pick_file() {
            self.open_path(&p);
        }
    }

    fn pick_bg_image(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter(tr("Images"), &["png", "jpg", "jpeg", "webp", "bmp"]).pick_file() {
            match image::open(&p) {
                Ok(i) => {
                    let mut img = i.to_rgba8();
                    if img.width() > 2400 {
                        img = image::imageops::resize(&img, 2400, (2400.0 * img.height() as f32 / img.width() as f32) as u32, image::imageops::FilterType::Triangle);
                    }
                    self.settings.bg_image = Some(Arc::new(img));
                    self.bg_preview_tex = None;
                    self.dirty = true;
                }
                Err(e) => self.show_toast(trf("Couldn't open the image: {}", &[&e])),
            }
        }
    }

    fn finish_text(&mut self) {
        if let Some(i) = self.editing_text.take() {
            if let Some(Shape::Text { text, .. }) = self.shapes.get(i) {
                if text.trim().is_empty() {
                    self.shapes.remove(i);
                    self.selected = None;
                }
            }
            self.dirty = true;
        }
    }

    // ------------------------------------------------------------ coordinates

    fn zoom_by(&mut self, k: f32) {
        self.zoom = (self.zoom * k).clamp(ZOOM_MIN, self.zoom_max);
    }

    fn to_base(&self, p: Pos2) -> P {
        let o = (p - self.img_rect.min) / self.disp_scale;
        [o.x - self.layout.off[0], o.y - self.layout.off[1]]
    }

    fn to_screen(&self, p: P) -> Pos2 {
        self.img_rect.min + vec2(p[0] + self.layout.off[0], p[1] + self.layout.off[1]) * self.disp_scale
    }

    fn refresh_texture(&mut self, ctx: &egui::Context) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if self.project.is_some() {
            self.changed_at = Some(std::time::Instant::now());
        }
        if self.base.is_none() {
            self.texture = None;
            self.shown = None;
            return;
        }
        let (img, layout) = if let Some(world) = self.crop_mode.as_ref().map(|c| c.world) {
            // the crop view shows the sheet itself, and more of it than the frame holds
            let s = Settings { mode: BgMode::None, auto_balance: false, ..self.settings.clone() };
            render(&self.shapes, world, self.sheet, &s)
        } else if let Some(i) = self.obj_crop.as_ref().map(|c| c.idx).filter(|i| *i < self.shapes.len()) {
            // the object being cropped is drawn by its crop view, whole
            let mut rest = self.shapes.clone();
            rest.remove(i);
            render(&rest, self.frame(), self.sheet, &self.settings)
        } else {
            render(&self.shapes, self.frame(), self.sheet, &self.settings)
        };
        self.layout = layout;
        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        match &mut self.texture {
            Some(t) => t.set(ci, egui::TextureOptions::LINEAR),
            None => self.texture = Some(ctx.load_texture("preview", ci, egui::TextureOptions::LINEAR)),
        }
        self.shown = Some(img);
    }

    /// Where the whole sheet is on the screen, or would be: the picture shows the frame of it.
    fn sheet_rect(&self) -> Rect {
        let [bw, bh] = self.base.unwrap_or([1, 1]);
        let (off, scale) = (self.layout.off, self.disp_scale);
        Rect::from_min_size(self.img_rect.min + vec2(off[0], off[1]) * scale, vec2(bw as f32, bh as f32) * scale)
    }

    /// Paints the censor block `shape` that is being drawn over the picture on the screen:
    /// each of its squares the mean colour of the picture under it, as it comes out once it
    /// is let go.
    fn paint_veil(&self, painter: &egui::Painter, shape: &Shape, ppp: f32) {
        let Some(img) = self.shown.as_ref() else { return };
        // the squares are counted on the frame, as the picture is drawn
        let f = self.frame();
        let at = [f[0] as f32, f[1] as f32];
        let mut moved = shape.clone();
        moved.translate([-at[0], -at[1]]);
        let Some(veil) = crate::veil::Veil::of(&moved, [f[2].max(0) as usize, f[3].max(0) as usize]) else { return };
        let (iw, ih, r) = (img.width() as usize, img.height() as usize, self.img_rect);
        if iw == 0 || ih == 0 || !r.is_positive() {
            return;
        }
        // a pixel of the picture that is shown, and where it is on the screen and on the frame
        let k = vec2(r.width() / iw as f32, r.height() / ih as f32);
        let on_frame = |x: f32, y: f32| {
            let b = self.to_base(r.min + vec2(x * k.x, y * k.y));
            [b[0] - at[0], b[1] - at[1]]
        };
        let pixel = |p: [f32; 2]| {
            let s = self.to_screen([p[0] + at[0], p[1] + at[1]]);
            ((s.x - r.left()) / k.x, (s.y - r.top()) / k.y)
        };
        let [l, t, rr, bb] = veil.reach();
        let ((x0, y0), (x1, y1)) = (pixel([l, t]), pixel([rr, bb]));
        let (x0, y0) = ((x0.floor().max(0.0) as usize).min(iw), (y0.floor().max(0.0) as usize).min(ih));
        let (x1, y1) = ((x1.ceil().max(0.0) as usize).min(iw), (y1.ceil().max(0.0) as usize).min(ih));
        // a large picture shown small is looked at only every few pixels
        let step = ((1.0 / (k.x * ppp)).floor() as usize).max(1);
        // colours by how solid they are, so that what is clear counts for nothing
        let mut sums = vec![[0u64; 5]; veil.squares()];
        for y in (y0..y1).step_by(step) {
            for x in (x0..x1).step_by(step) {
                if let Some(q) = veil.square(on_frame(x as f32 + 0.5, y as f32 + 0.5)) {
                    let p = img.get_pixel(x as u32, y as u32).0;
                    let (a, s) = (p[3] as u64, &mut sums[q]);
                    *s = [s[0] + p[0] as u64 * a, s[1] + p[1] as u64 * a, s[2] + p[2] as u64 * a, s[3] + a, s[4] + 1];
                }
            }
        }
        let mut mesh = egui::Mesh::default();
        for (q, [sr, sg, sb, sa, n]) in sums.into_iter().enumerate().filter(|s| s.1[4] > 0) {
            let of = |v: u64| ((v + sa / 2) / sa.max(1)) as u8;
            let colour = Color32::from_rgba_unmultiplied(of(sr), of(sg), of(sb), ((sa + n / 2) / n) as u8);
            let first = mesh.vertices.len() as u32;
            for p in veil.corners(q) {
                mesh.colored_vertex(self.to_screen([p[0] + at[0], p[1] + at[1]]), colour);
            }
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first, first + 2, first + 3);
        }
        // only over the frame, as the block is drawn
        let frame = Rect::from_two_pos(self.to_screen(at), self.to_screen([at[0] + f[2] as f32, at[1] + f[3] as f32]));
        painter.with_clip_rect(painter.clip_rect().intersect(frame)).add(egui::Shape::mesh(mesh));
    }

    /// The colour of the picture under `p` on the screen, without see-through.
    fn colour_at(&self, p: Pos2) -> Option<Color32> {
        let img = self.shown.as_ref()?;
        let r = self.img_rect;
        if !r.contains(p) || !self.seen_rect.contains(p) {
            return None;
        }
        let (across, down) = ((p.x - r.left()) / r.width(), (p.y - r.top()) / r.height());
        let x = (across * img.width() as f32) as u32;
        let y = (down * img.height() as f32) as u32;
        let px = img.get_pixel(x.min(img.width() - 1), y.min(img.height() - 1));
        if self.video.open() {
            // the sheet over a recording is clear: what is seen is what is drawn, on the
            // picture of the recording, of which this may be a frame
            let whole = self.sheet_rect();
            let under = self.video.colour_at((p.x - whole.left()) / whole.width(), (p.y - whole.top()) / whole.height())?;
            let solid = px[3] as u32;
            let mix = |over: u8, under: u8| ((over as u32 * solid + under as u32 * (255 - solid) + 127) / 255) as u8;
            return Some(Color32::from_rgb(mix(px[0], under.r()), mix(px[1], under.g()), mix(px[2], under.b())));
        }
        Some(Color32::from_rgb(px[0], px[1], px[2]))
    }

    /// The eyedropper over the picture: the pointer is a cross with the colour under it beside
    /// it, and a click hands that colour to the colour picker.
    fn dropper_ui(&mut self, ui: &mut Ui, resp: &egui::Response) {
        let ctx = ui.ctx().clone();
        let Some(p) = resp.hover_pos().or(resp.interact_pointer_pos()) else { return };
        let Some(c) = self.colour_at(p) else { return };
        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("dropper")));
        let at = p + vec2(22.0, 22.0);
        painter.circle_filled(at, 14.0, c);
        painter.circle_stroke(at, 15.0, Stroke::new(2.0, Color32::WHITE));
        painter.circle_stroke(at, 16.5, Stroke::new(1.0, Color32::from_black_alpha(160)));
        if resp.clicked() || resp.drag_started() {
            self.dropped = Some(c);
            self.dropper = false;
        }
    }

    // ------------------------------------------------------------ input

    fn handle_keys(&mut self, ctx: &egui::Context) {
        // a window of the program over a recording has the keys: the recording gets none
        let over = self.countdown.is_some() || self.rec.open() || self.history_win.open || self.dialog.is_some() || self.models_win.open || self.prefs_win.open || self.snippet.open || self.update.open;
        self.video.under(over);
        // the keys pressed are a new shortcut, not what they do otherwise
        if self.prefs_win.choosing_keys() {
            return;
        }
        // while the seconds to a screenshot are counted, the keys do nothing but call it off
        if self.countdown.is_some() {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.cancel_countdown();
            }
            return;
        }
        // the windows of a recording take the keys they need themselves; the tools that
        // draw over a recording have theirs first
        if self.rec.open() || self.video.open() {
            if self.video.open() && !self.rec.open() {
                if over {
                    self.keys_over_video(ctx);
                } else {
                    self.video_keys(ctx);
                }
            }
            return;
        }
        let typing = ctx.text_edit_focused();
        let events = ctx.input(|i| i.events.clone());
        let mut pasted = false;
        for ev in events {
            match ev {
                egui::Event::Key { key, pressed: true, modifiers, .. } => {
                    let cmd = modifiers.command;
                    if cmd {
                        match key {
                            Key::O => self.open_dialog(),
                            Key::S => self.save_as(),
                            Key::Z if modifiers.shift => self.do_redo(),
                            Key::Z => self.do_undo(),
                            Key::Y if HISTORY_KEY != Key::Y => self.do_redo(),
                            Key::A if !typing => self.start_capture(ctx),
                            Key::P => self.snippet.open = true,
                            HISTORY_KEY if !typing => {
                                if self.history_win.open {
                                    self.close_history();
                                } else {
                                    self.open_history();
                                }
                            }
                            Key::Comma => self.prefs_win.open = true,
                            Key::M => self.share(),
                            // with Shift the window library hands the key over as it is
                            Key::V if modifiers.shift && !typing => {
                                self.paste_as_new();
                            }
                            Key::V if !typing && !pasted => {
                                pasted = true;
                                self.paste();
                            }
                            Key::R if modifiers.shift => {
                                if self.crop.is_some() {
                                    self.push_undo();
                                }
                                self.crop = None;
                                self.crop_mode = None;
                                self.dirty = true;
                            }
                            Key::R => self.toggle_crop(),
                            Key::Plus | Key::Equals => self.zoom_by(1.2),
                            Key::Minus => self.zoom_by(0.8),
                            Key::Num0 => {
                                self.zoom = 1.0;
                                self.pan = Vec2::ZERO;
                            }
                            Key::Q | Key::W => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                            Key::X if !typing => self.delete_selected(),
                            Key::D if !typing => self.duplicate_selected(),
                            Key::CloseBracket if !typing => self.restack_selected(true),
                            Key::OpenBracket if !typing => self.restack_selected(false),
                            _ => {}
                        }
                    } else if !typing {
                        match key {
                            Key::Escape => {
                                if self.dropper {
                                    self.dropper = false;
                                } else if self.pop.is_some() {
                                    self.pop = None;
                                } else if self.obj_crop.is_some() {
                                    self.leave_obj_crop();
                                } else if self.crop_mode.is_some() {
                                    self.toggle_crop();
                                } else if self.cut.is_some() {
                                    self.cut = None;
                                } else if self.dialog.is_some() {
                                    self.close_dialog();
                                } else if self.models_win.open {
                                    self.models_win.open = false;
                                } else if self.history_win.open {
                                    // the question goes first, then the window
                                    if self.history_win.confirm.take().is_none() {
                                        self.close_history();
                                    }
                                } else if self.snippet.open {
                                    self.snippet.open = false;
                                } else {
                                    self.selected = None;
                                }
                            }
                            Key::Delete | Key::Backspace if !self.models_win.open => self.delete_selected(),
                            Key::Enter if self.obj_crop.is_some() => self.apply_obj_crop(),
                            Key::Enter if self.crop_mode.is_some() => self.apply_crop(),
                            // smaller and larger, as in Photoshop; held down, the key repeats
                            Key::OpenBracket | Key::CloseBracket if !matches!(self.tool, Tool::Select | Tool::Text) => {
                                let step = if key == Key::CloseBracket { 1.0 } else { -1.0 };
                                let s = &mut self.tool_size[self.tool as usize];
                                *s = (s.round() + step).clamp(SIZE_MIN, SIZE_MAX);
                                self.restroke();
                            }
                            Key::I if self.base.is_some() && !self.snippet.open && self.dialog.is_none() && !self.models_win.open && !self.prefs_win.open && !self.update.open => self.insert_image_dialog(),
                            Key::X if self.base.is_some() && !self.snippet.open && self.dialog.is_none() && !self.models_win.open && !self.prefs_win.open && !self.update.open => self.toggle_cut(),
                            _ => {
                                let t = match key {
                                    Key::Num0 | Key::S => Some(Tool::Select),
                                    Key::Num1 | Key::P | Key::D => Some(Tool::Pen),
                                    Key::Num2 | Key::T => Some(Tool::Text),
                                    Key::Num3 | Key::L => Some(Tool::Line),
                                    Key::Num4 | Key::A => Some(Tool::Arrow),
                                    Key::Num5 | Key::R => Some(Tool::Rect),
                                    Key::Num6 | Key::O => Some(Tool::Oval),
                                    Key::Num7 | Key::H => Some(Tool::Highlighter),
                                    Key::Num8 | Key::C => Some(Tool::Censor),
                                    Key::Num9 | Key::N => Some(Tool::Number),
                                    Key::J => Some(Tool::Heal),
                                    _ => None,
                                };
                                if let Some(t) = t {
                                    if self.base.is_some() && !self.snippet.open && self.dialog.is_none() && !self.models_win.open {
                                        self.set_tool(t);
                                    }
                                }
                            }
                        }
                    } else if key == Key::Escape {
                        if self.models_win.open && self.editing_text.is_none() {
                            self.models_win.open = false;
                        } else {
                            self.finish_text();
                        }
                    }
                }
                // Ctrl+V comes as one of these, not as a key: as a paste of text, or, when the
                // clipboard holds only a picture, as a paste of that picture
                egui::Event::Paste(_) | egui::Event::PasteImage(_) if !typing && !pasted => {
                    pasted = true;
                    self.paste();
                }
                // the selected object alone, or with nothing selected the whole picture
                egui::Event::Copy if !typing && self.base.is_some() => {
                    if !self.copy_selected() {
                        self.copy_image();
                    }
                }
                _ => {}
            }
        }
    }

    fn set_tool(&mut self, t: Tool) {
        self.finish_text();
        self.leave_obj_crop();
        self.cut = None;
        self.tool = t;
        self.fresh_censor = None;
        if t != Tool::Select {
            self.selected = None;
        }
    }

    fn toggle_crop(&mut self) {
        if self.base.is_none() {
            return;
        }
        self.leave_obj_crop();
        self.cut = None;
        if self.crop_mode.is_some() {
            self.crop_mode = None;
        } else {
            let f = self.frame();
            let rect = [f[0] as f32, f[1] as f32, (f[0] + f[2]) as f32, (f[1] + f[3]) as f32];
            self.finish_text();
            self.selected = None;
            self.drag = None;
            self.crop_mode = Some(CropState { rect, drag: None, world: self.crop_world(rect, None) });
        }
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.dirty = true;
    }

    /// The part of the sheet the crop view shows: the sheet as it was opened, the frame and
    /// what lies on the sheet, with room around them to pull the frame further out. It only
    /// ever grows from `before`, so the view does not jump while a frame is being set.
    fn crop_world(&self, rect: [f32; 4], before: Option<Frame>) -> Frame {
        let [bw, bh] = self.base.unwrap_or([1, 1]);
        // the pictures of a recording end where they end: no frame goes further
        if self.video.open() {
            return [0, 0, bw as i32, bh as i32];
        }
        let (bw, bh) = (bw as f32, bh as f32);
        let mut u = [rect[0].min(0.0), rect[1].min(0.0), rect[2].max(bw), rect[3].max(bh)];
        // an object lying partly off the sheet is shown whole, within reason
        let reach = bw.max(bh);
        for s in &self.shapes {
            let b = s.bounds();
            u = [u[0].min(b[0].max(-reach)), u[1].min(b[1].max(-reach)), u[2].max(b[2].min(bw + reach)), u[3].max(b[3].min(bh + reach))];
        }
        let room = ((u[2] - u[0]).max(u[3] - u[1]) * 0.18).max(48.0);
        // no more than the screen can show as one picture
        let limit = MAX_SHEET.min(self.max_texture).max(1);
        let fits = |len: f32| room.min(((limit as f32 - len) / 2.0 - 1.0).floor().max(0.0));
        let (rx, ry) = (fits(u[2] - u[0]), fits(u[3] - u[1]));
        let mut w = [(u[0] - rx).floor() as i32, (u[1] - ry).floor() as i32, (u[2] + rx).ceil() as i32, (u[3] + ry).ceil() as i32];
        if let Some(b) = before {
            w = [w[0].min(b[0]), w[1].min(b[1]), w[2].max(b[0] + b[2]), w[3].max(b[1] + b[3])];
        }
        let grown = [w[0], w[1], w[2] - w[0], w[3] - w[1]];
        // a sheet can't grow without end
        let too_large = grown[2] > limit || grown[3] > limit || grown[2] as i64 * grown[3] as i64 > 120_000_000;
        match before {
            Some(b) if too_large => b,
            _ => [grown[0], grown[1], grown[2].min(MAX_SHEET), grown[3].min(MAX_SHEET)],
        }
    }

    fn apply_crop(&mut self) {
        let Some(cm) = self.crop_mode.take() else { return };
        let Some([bw, bh]) = self.base else { return };
        let (x0, y0) = (cm.rect[0].round() as i32, cm.rect[1].round() as i32);
        let frame = [x0, y0, (cm.rect[2].round() as i32 - x0).clamp(1, MAX_SHEET), (cm.rect[3].round() as i32 - y0).clamp(1, MAX_SHEET)];
        let new = (frame != [0, 0, bw as i32, bh as i32]).then_some(frame);
        if new != self.crop {
            // over a recording the step back is the recording's
            if !self.video.open() {
                self.push_undo();
            }
            self.crop = new;
        }
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.dirty = true;
    }

    /// Pulls the crop frame in to what lies on the sheet, leaving out the bare sheet around it.
    fn trim_crop(&mut self) {
        let Some(cm) = self.crop_mode.as_ref() else { return };
        let (x0, y0) = (cm.rect[0].round() as i32, cm.rect[1].round() as i32);
        let frame = [x0, y0, (cm.rect[2].round() as i32 - x0).clamp(1, MAX_SHEET), (cm.rect[3].round() as i32 - y0).clamp(1, MAX_SHEET)];
        let pm = annotate(&self.shapes, frame, self.sheet);
        match content_bounds(&pm, self.sheet) {
            Some([l, t, r, b]) => {
                if let Some(cm) = self.crop_mode.as_mut() {
                    cm.rect = [(x0 + l as i32) as f32, (y0 + t as i32) as f32, (x0 + r as i32) as f32, (y0 + b as i32) as f32];
                }
            }
            None => self.show_toast(tr("There is nothing but the sheet in the frame")),
        }
    }

    fn handle_drop(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(f) = dropped.first() {
            let p = f.path().to_path_buf();
            if p.as_os_str().is_empty() {
                if let Ok(bytes) = f.bytes() {
                    match image::load_from_memory(&bytes) {
                        Ok(img) => self.set_image(img.to_rgba8(), tr("Dropped Image").into(), tr("Drag and drop").into(), None, true),
                        Err(e) => self.show_toast(trf("Couldn't open the image: {}", &[&e])),
                    }
                }
            } else {
                self.open_path(&p);
            }
        }
    }
}

/// Whether a file is a recording of the screen, by its name.
fn is_recording(p: &std::path::Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
}

/// The setting that keeps whether the window was maximised when the program last closed.
const WINDOW_MAXIMIZED: &str = "window_maximized";

/// Whether the window opens maximised, as it was when the program last closed. A window that
/// was minimised then opens as it was before it was minimised: opened minimised, it would
/// look as if the program had not started.
pub fn starts_maximized() -> bool {
    maximized_in(crate::models::read_setting(WINDOW_MAXIMIZED).as_deref())
}

fn maximized_in(value: Option<&str>) -> bool {
    value == Some("on")
}

/// Whether the window runs under Wayland (where it can only be minimised, not hidden).
pub fn is_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

/// Opens a file or a folder with what the system opens it with. On Windows the path goes
/// straight to the shell and never through the command interpreter, which reads `%NAME%` and
/// `&` in a path as its own: a folder named for it could run a command.
#[cfg(target_os = "windows")]
pub fn open_with_system(p: &std::path::Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (verb, file) = (wide("open".as_ref()), wide(p.as_os_str()));
    // an answer above 32 says it was opened
    unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) as usize > 32 }
}

#[cfg(not(target_os = "windows"))]
pub fn open_with_system(p: &std::path::Path) -> bool {
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(p).spawn();
    #[cfg(not(target_os = "macos"))]
    let r = std::process::Command::new("xdg-open").arg(p).spawn();
    r.is_ok()
}

// ================================================================ UI

impl eframe::App for App {
    /// What was drawn last gets to the history before the window is gone.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // a recording that is going on is ended and its file put in order
        self.rec.finish_now();
        self.video.close();
        self.film_keep(false);
        self.video_left();
        self.finish_text();
        self.save_project();
        if let Some(s) = &self.saver {
            s.flush();
        }
        if self.shot.is_none() {
            if let Some(m) = self.maximized {
                let _ = crate::models::write_setting(WINDOW_MAXIMIZED, if m { "on" } else { "off" });
            }
        }
    }

    /// Works the pointer and the keys from the script given with a screenshot of the window
    /// (`SKRINCHIK_POINTER`), one step each frame: `move x,y`, `press x,y`, `release`, `type text`,
    /// `away`, `scroll dy`, `key Name` (with `ctrl+` or `shift+` before the name), `copy`, `paste`, `wait`, and
    /// `hold shift+alt` for keys kept down from then on (`hold` alone lets them go).
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        let Some(shot) = &mut self.shot else { return };
        if shot.frames < 12 {
            return;
        }
        let Some(step) = shot.script.pop_front() else { return };
        let (word, rest) = step.split_once(' ').unwrap_or((step.as_str(), ""));
        let at = |rest: &str| {
            let (x, y) = rest.split_once(',')?;
            Some(pos2(x.trim().parse().ok()?, y.trim().parse().ok()?))
        };
        let button = |pos: Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        match word {
            "move" | "press" => {
                if let Some(p) = at(rest) {
                    shot.pointer = p;
                    raw.events.push(egui::Event::PointerMoved(p));
                    if word == "press" {
                        raw.events.push(button(p, true));
                    }
                }
            }
            "release" => raw.events.push(button(shot.pointer, false)),
            "away" => raw.events.push(egui::Event::PointerGone),
            // the wheel turned: `scroll -400` moves what is under the pointer up by so many points
            "scroll" => {
                if let Ok(dy) = rest.trim().parse::<f32>() {
                    raw.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE });
                }
            }
            "copy" => raw.events.push(egui::Event::Copy),
            "paste" => raw.events.push(egui::Event::Paste(String::new())),
            "type" => raw.events.push(egui::Event::Text(rest.to_string())),
            "hold" => {
                let held = rest.split('+').fold(egui::Modifiers::NONE, |held, name| match name.trim() {
                    "shift" => held | egui::Modifiers::SHIFT,
                    "alt" => held | egui::Modifiers::ALT,
                    _ => held,
                });
                // they stay down until the next such step: no key of the board says otherwise
                raw.events.push(egui::Event::ModifiersChanged(held));
            }
            "key" => {
                let mut modifiers = egui::Modifiers::NONE;
                let mut name = rest.trim();
                while let Some((m, tail)) = name.split_once('+') {
                    match m {
                        "ctrl" => modifiers = modifiers | egui::Modifiers::COMMAND,
                        "shift" => modifiers = modifiers | egui::Modifiers::SHIFT,
                        _ => {}
                    }
                    name = tail;
                }
                if let Some(key) = Key::from_name(name) {
                    raw.events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
                }
            }
            _ => {}
        }
    }

    /// Runs every frame, and also while the window is hidden during a screen capture,
    /// so the finished capture can bring the window back.
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.note_maximized(ctx);
        // a recording goes on and ends whether the window is shown or not
        for event in self.rec.poll(ctx) {
            self.record_event(ctx, event);
        }
        // Wayland: only the tray's token brings the window back from where it was minimised
        if std::mem::take(&mut self.coming_back) {
            #[cfg(target_os = "linux")]
            if let Some(token) = self.raise_token.take() {
                crate::raise::activate(frame, &token);
            }
            self.raise_token = None;
        }
        if let Some(path) = self.to_watch.take() {
            let event = self.video.show(ctx, &path);
            self.video_event(ctx, event);
        }
        self.take_asked(ctx);
        #[cfg(target_os = "macos")]
        self.take_opened(ctx);
        // once the window is up, what it was started for besides
        if self.frame_no >= 2 {
            match self.then.take() {
                Some(crate::instance::Ask::Delayed(secs)) => self.start_countdown(ctx, secs),
                Some(crate::instance::Ask::Record) => self.start_recording(ctx),
                _ => {}
            }
        }
        // the tray icon shows a recording that goes on and can stop it
        let recording = self.rec.recording_now();
        if let Some(listener) = &mut self.instance {
            listener.set_recording(recording);
        }
        let event = self.video.poll(ctx, self.rec.open());
        self.video_event(ctx, event);
        if self.countdown.as_ref().is_some_and(|c| std::time::Instant::now() >= c.at) {
            let near = self.countdown.as_ref().and_then(|c| c.near);
            self.cancel_countdown();
            self.capture_near(ctx, near);
        }
        let Some(rx) = &self.capture_rx else { return };
        match rx.try_recv() {
            Ok(r) => {
                self.capture_rx = None;
                if let Some(h) = self.win {
                    cover::hide_from_capture(h, false);
                }
                // Windows and macOS: the window comes back over the screen, as the picker over the frozen screen
                let r = match r {
                    Ok(cap) if cap.windows.is_some() => {
                        let p = picker::Picker::new(cap, self.show_pointer);
                        // cloaked until the picker is drawn over the desktop: shown at once,
                        // the window would first show its last picture stretched to that size
                        let d = p.desktop();
                        self.cloak_for_change(p.pixels(), true);
                        self.covered = cover::cover(frame, d);
                        if self.covered.is_none() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
                        }
                        self.picker = Some(p);
                        None
                    }
                    other => Some(other),
                };
                if self.capture_hidden {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    self.capture_hidden = false;
                }
                // not with the picker, which puts the window over the desktop and back itself
                if self.maximize_when_shown && r.is_some() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                }
                self.maximize_when_shown = false;
                // with nothing to choose from the window comes back as it was, at once
                if self.uncloak.is_none() {
                    if let Some(h) = self.win {
                        cover::cloak(h, false);
                    }
                }
                // with the picker the window was opened for still to come, it stays one
                let done = r.is_some();
                match r {
                    Some(Ok(cap)) => {
                        let name = trf("Screenshot {}", &[&clock_now()]);
                        self.set_image(cap.image, name, tr("Screenshot").into(), None, true);
                    }
                    // a window opened only for this screenshot has nothing else to show; but on
                    // macOS it says that the permission to see the screen is missing
                    Some(Err(_)) if self.capture_only && self.base.is_none() && !cfg!(target_os = "macos") => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Some(Err(e)) => self.show_toast(e),
                    None => {}
                }
                if done {
                    self.capture_only = false;
                }
                ctx.request_repaint();
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.capture_rx = None;
                if let Some(h) = self.win {
                    cover::hide_from_capture(h, false);
                }
                if self.capture_hidden {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    self.capture_hidden = false;
                }
                if let Some(h) = self.win {
                    cover::cloak(h, false);
                }
            }
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.capture_hidden && is_wayland() {
            return [0.0, 0.0, 0.0, 0.0];
        }
        [0.114, 0.114, 0.125, 1.0]
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame_no += 1;
        self.uncloak_when_drawn(&ctx);
        if ctx.input(|i| !i.pointer.any_down() && !i.pointer.any_released()) {
            self.pop_just_closed = None;
        }
        if let Some(p) = &mut self.picker {
            if let Some(saved) = &self.covered {
                cover::keep(saved, p.desktop());
            }
            if let Some(outcome) = p.ui(ui) {
                self.show_pointer = p.show_pointer;
                let pixels = p.pixels();
                self.picker = None;
                // nothing was taken, and this window was opened only to take it: it closes
                // without first showing itself as the program's window
                let closing = matches!(outcome, picker::Outcome::Cancel) && self.capture_only && self.base.is_none();
                match self.covered.take() {
                    Some(saved) if closing => cover::hide(saved),
                    Some(saved) => {
                        // cloaked until it has drawn itself at its own size again, or it
                        // would first show the picker squeezed into it
                        self.cloak_for_change(pixels, false);
                        cover::restore(saved);
                    }
                    None if closing => ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false)),
                    None => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                    }
                }
                match outcome {
                    picker::Outcome::Take(img) => {
                        let name = trf("Screenshot {}", &[&clock_now()]);
                        self.set_image(img, name, tr("Screenshot").into(), None, true);
                    }
                    picker::Outcome::Cancel if closing => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    picker::Outcome::Cancel => {}
                }
                self.capture_only = false;
            }
            return;
        }
        self.handle_keys(&ctx);
        self.handle_drop(&ctx);
        self.poll_background(&ctx);
        if self.demo_capture && self.frame_no == 5 {
            self.demo_capture = false;
            self.start_capture(&ctx);
        }
        if self.demo_countdown && self.frame_no == 5 {
            self.demo_countdown = false;
            self.start_countdown(&ctx, 600);
        }
        if self.capture_hidden && is_wayland() {
            // draw nothing: the window is see-through while the screen is captured
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        }
        self.max_texture = ctx.input(|i| i.max_texture_side).clamp(256, MAX_SHEET as usize) as i32;
        self.video_frame();
        self.refresh_texture(&ctx);
        self.history_tick(&ctx);

        let full = ui.max_rect();
        ui.painter().rect_filled(full, CornerRadius::ZERO, CANVAS);

        let sidebar = Rect::from_min_size(full.min, vec2(SIDEBAR_W, full.height()));
        if self.video.open() {
            // a recording takes the place of the picture, with or without one open: the
            // sheet over it is drawn on with the tools of the panel, between the name of the
            // recording and its time line
            let canvas = Rect::from_min_max(pos2(full.left() + SIDEBAR_W, full.top() + self.video.top()), pos2(full.right(), full.bottom() - self.video.bottom()));
            self.canvas_ui(ui, canvas);
            self.sidebar_ui(ui, sidebar);
        } else if self.base.is_none() {
            self.welcome_ui(ui, full);
        } else {
            let canvas = Rect::from_min_max(pos2(full.left() + SIDEBAR_W, full.top()), full.max);
            self.canvas_ui(ui, canvas);
            self.sidebar_ui(ui, sidebar);
        }
        // under the window's own buttons, which it leaves room for
        let event = self.video.ui(ui, full, SIDEBAR_W);
        self.video_event(&ctx, event);
        self.window_buttons(ui, full);
        self.popovers(ui);
        self.text_popover(ui);
        self.snippet_ui(ui, full);
        self.models_ui(ui, full);
        self.history_ui(ui, full);
        self.dialogs(ui, full);
        self.countdown_ui(ui, full);
        if let Some(event) = self.rec.ui(ui, full) {
            self.record_event(ui.ctx(), event);
        }
        // a run that takes a picture of the window asks GitHub nothing
        let quiet = self.shot.is_some() || cfg!(test);
        if let Some(notice) = self.update.tick(ui.ctx(), quiet, self.prefs.check_updates) {
            self.show_toast(notice);
        }
        match self.update.ui(ui, full) {
            Some(crate::update_view::Event::Toast(t)) => self.show_toast(t),
            Some(crate::update_view::Event::Quit) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            // the new version is installed: it is started, and this one closes
            Some(crate::update_view::Event::Restart) => match crate::update::own_file().map(|exe| std::process::Command::new(exe).arg(crate::instance::NEW_WINDOW).spawn()) {
                Some(Ok(_)) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                Some(Err(e)) => self.show_toast(trf("Could not start Skrinchik again: {}", &[&e])),
                None => self.show_toast(tr("Could not start Skrinchik again: its file is not found").to_string()),
            },
            None => {}
        }
        match preferences::ui(&mut self.prefs_win, ui, full, &mut self.prefs, &mut self.bg_prefs) {
            Some(preferences::Told::Copy(t)) => {
                if let Some(cb) = self.clipboard.as_mut() {
                    let _ = cb.set_text(t);
                }
                self.show_toast(tr("Command Copied"));
            }
            Some(preferences::Told::Notice(t)) => self.show_toast(t),
            None => {}
        }
        if std::mem::take(&mut self.prefs_win.wants_codec) {
            self.rec.ask_for_codec();
        }
        if std::mem::take(&mut self.prefs_win.wants_license) {
            self.rec.show_license();
        }
        self.toast_ui(ui, full);
        self.resize_edges(ui, full);
        self.screenshot_step(&ctx);
        if self.capture_rx.is_some() || self.shot.is_some() {
            ctx.request_repaint();
        }
    }
}

/// The time of day on the clock of this place, for the name of a picture.
fn clock_now() -> String {
    history::clock(history::now(), history::local_offset())
}

impl App {
    fn screenshot_step(&mut self, ctx: &egui::Context) {
        let busy = self.busy();
        let Some(shot) = &mut self.shot else { return };
        // A download or a recognition is given time to finish before the picture is taken.
        if !(busy && shot.frames >= 100 && shot.started.elapsed() < std::time::Duration::from_secs(180)) {
            shot.frames += 1;
        }
        ctx.request_repaint();
        if shot.frames >= 120 && !shot.requested {
            shot.requested = true;
            // a picture does not show the pointer: a scripted run says which one it would be
            if shot.scripted {
                eprintln!("cursor: {:?}", ctx.output(|o| o.cursor_icon));
            }
            let slot = shot.result.clone();
            ctx.request_screenshot(move |img| {
                *slot.lock().unwrap() = Some(img);
            });
        }
        let got = shot.result.lock().unwrap().take();
        if let Some(img) = got {
            let [w, h] = img.resolution();
            let mut buf = RgbaImage::new(w as u32, h as u32);
            for (d, s) in buf.pixels_mut().zip(img.pixels()) {
                // the framebuffer's colour channels are what's on screen; its alpha isn't meaningful
                *d = image::Rgba([s.r(), s.g(), s.b(), 255]);
            }
            if let Some(dir) = shot.path.parent() {
                if !dir.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(dir);
                }
            }
            if let Err(e) = buf.save(&shot.path) {
                eprintln!("could not save screenshot: {e}");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if shot.frames > 900 {
            eprintln!("screenshot timed out");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn drag_region(&self, ui: &mut Ui, rect: Rect, id: &str) {
        let resp = ui.interact(rect, Id::new(id), Sense::click_and_drag());
        if resp.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if resp.double_clicked() {
            let maxed = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
        }
    }

    fn window_buttons(&mut self, ui: &mut Ui, full: Rect) {
        // macOS has its own, at the left
        #[cfg(target_os = "macos")]
        if let Some(h) = self.win {
            cover::dress(h, HEADER_H);
            return;
        }
        let y = full.top() + 23.0;
        let xs = [full.right() - 97.0, full.right() - 61.0, full.right() - 24.0];
        let glyphs = [ic::MINUS, ic::SQUARE, ic::X];
        for (i, (x, g)) in xs.iter().zip(glyphs).enumerate() {
            let rect = Rect::from_center_size(pos2(*x, y), vec2(26.0, 26.0));
            let resp = ui.interact(rect, Id::new(("winbtn", i)), Sense::click());
            let fill = if resp.hovered() { Color32::from_rgb(0x30, 0x30, 0x34) } else { PILL };
            ui.painter().circle_filled(rect.center(), 12.5, fill);
            icon(ui, rect.center(), g, 13.0, TEXT);
            if resp.clicked() {
                let ctx = ui.ctx();
                match i {
                    0 => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                    1 => {
                        let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
                    }
                    _ => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                }
            }
        }
    }

    fn resize_edges(&mut self, ui: &mut Ui, full: Rect) {
        use egui::ResizeDirection as R;
        let maxed = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        // macOS resizes the window by its edges itself
        if maxed || cfg!(target_os = "macos") {
            return;
        }
        let m = 5.0;
        let zones = [
            (Rect::from_min_max(full.min, pos2(full.left() + m * 2.0, full.top() + m * 2.0)), R::NorthWest, egui::CursorIcon::ResizeNwSe),
            (Rect::from_min_max(pos2(full.right() - m * 2.0, full.top()), pos2(full.right(), full.top() + m * 2.0)), R::NorthEast, egui::CursorIcon::ResizeNeSw),
            (Rect::from_min_max(pos2(full.left(), full.bottom() - m * 2.0), pos2(full.left() + m * 2.0, full.bottom())), R::SouthWest, egui::CursorIcon::ResizeNeSw),
            (Rect::from_min_max(pos2(full.right() - m * 2.0, full.bottom() - m * 2.0), full.max), R::SouthEast, egui::CursorIcon::ResizeNwSe),
            (Rect::from_min_max(full.min, pos2(full.right(), full.top() + m)), R::North, egui::CursorIcon::ResizeVertical),
            (Rect::from_min_max(pos2(full.left(), full.bottom() - m), full.max), R::South, egui::CursorIcon::ResizeVertical),
            (Rect::from_min_max(full.min, pos2(full.left() + m, full.bottom())), R::West, egui::CursorIcon::ResizeHorizontal),
            (Rect::from_min_max(pos2(full.right() - m, full.top()), full.max), R::East, egui::CursorIcon::ResizeHorizontal),
        ];
        for (i, (rect, dir, cursor)) in zones.into_iter().enumerate() {
            let resp = ui.interact(rect, Id::new(("resize", i)), Sense::drag());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(cursor);
            }
            if resp.drag_started() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
            }
        }
    }

    // ------------------------------------------------------------ welcome

    fn welcome_ui(&mut self, ui: &mut Ui, full: Rect) {
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(full, CornerRadius::ZERO, SIDEBAR);
        self.drag_region(ui, Rect::from_min_max(pos2(full.left() + BUTTONS_LEFT + 84.0, full.top()), pos2(full.right() - BUTTONS_RIGHT - 44.0, full.top() + HEADER_H)), "welcome-drag");
        if round_icon_button(ui, Rect::from_center_size(full.min + vec2(BUTTONS_LEFT + 22.0, 22.0), vec2(34.0, 34.0)), Id::new("w-snip"), ic::CODE, 18.0, false, None, true)
            .on_hover_text(tr("Code Snippet (Ctrl+P)"))
            .clicked()
        {
            self.snippet.open = true;
        }
        if !self.history.is_empty()
            && round_icon_button(ui, Rect::from_center_size(full.min + vec2(BUTTONS_LEFT + 62.0, 22.0), vec2(34.0, 34.0)), Id::new("w-history"), ic::CLOCK_COUNTER_CLOCKWISE, 18.0, false, None, true)
                .on_hover_text(tr("History (Ctrl+H)"))
                .clicked()
        {
            self.open_history();
        }
        ui.painter().text(pos2(full.center().x, full.top() + 22.0), Align2::CENTER_CENTER, APP_NAME, bold(15.0), TEXT);
        let mresp = round_icon_button(ui, Rect::from_center_size(pos2(full.right() - BUTTONS_RIGHT - 24.0, full.top() + 23.0), vec2(34.0, 34.0)), Id::new("w-menu"), ic::LIST, 18.0, false, None, true);
        if mresp.clicked() {
            self.toggle_pop(Pop::Menu, mresp.rect.left_bottom() + vec2(-190.0, 6.0));
        }
        // where the screen can be recorded there is one button more: the rest moves up a little
        let recording = crate::record_view::AVAILABLE;
        let c = full.center() - vec2(0.0, if recording { 24.0 } else { 0.0 });
        // a framed picture placeholder made of simple shapes
        let frame = Rect::from_center_size(c - vec2(0.0, 120.0), vec2(120.0, 84.0));
        ui.painter().rect_filled(frame, CornerRadius::same(14), Color32::from_rgb(0x3f, 0xd6, 0xc6));
        let inner = frame.shrink(12.0);
        ui.painter().rect_filled(inner, CornerRadius::same(6), Color32::from_rgb(0x2b, 0x6f, 0xd6));
        ui.painter().circle_filled(inner.left_top() + vec2(20.0, 18.0), 8.0, Color32::from_rgb(0xf6, 0xd3, 0x2d));
        ui.painter().text(c - vec2(0.0, 30.0), Align2::CENTER_CENTER, tr("Dress Up a Screenshot"), bold(28.0), TEXT);
        ui.painter().text(c + vec2(0.0, 8.0), Align2::CENTER_CENTER, tr("Drop an image here to start"), regular(15.0), DIM);
        let b1 = Rect::from_center_size(c + vec2(0.0, 70.0), vec2(240.0, 44.0));
        if pill_button(ui, b1, Id::new("w-shot"), tr("Take a Screenshot…"), Some(ic::SELECTION_PLUS), ACCENT, ACCENT_HOVER, 22.0).clicked() {
            self.start_capture(&ctx);
        }
        // the same with a delay: the menu the button of the side panel opens
        let later = Rect::from_center_size(pos2(b1.right() + 30.0, b1.center().y), vec2(44.0, 44.0));
        let lresp = pill_button(ui, later, Id::new("w-shot-later"), "", Some(ic::TIMER), BTN, BTN_HOVER, 22.0);
        if lresp.clicked() {
            self.toggle_pop(Pop::Shot, later.left_bottom() + vec2(0.0, 6.0));
        }
        if self.pop.is_none() {
            lresp.on_hover_text(tr("Take a Screenshot with a Delay"));
        }
        let mut y = 124.0;
        if recording {
            let b = Rect::from_center_size(c + vec2(0.0, y), vec2(240.0, 44.0));
            if pill_button(ui, b, Id::new("w-record"), tr("Record the Screen…"), Some(ic::RECORD), BTN, BTN_HOVER, 22.0).clicked() {
                self.start_recording(&ctx);
            }
            y += 54.0;
        }
        let b2 = Rect::from_center_size(c + vec2(0.0, y), vec2(240.0, 44.0));
        if pill_button(ui, b2, Id::new("w-open"), tr("Open File…"), Some(ic::FOLDER_OPEN), BTN, BTN_HOVER, 22.0).clicked() {
            self.open_dialog();
        }
        let b3 = Rect::from_center_size(c + vec2(0.0, y + 48.0), vec2(240.0, 28.0));
        let r3 = ui.interact(b3, Id::new("w-sample"), Sense::click());
        ui.painter().text(b3.center(), Align2::CENTER_CENTER, tr("or try a sample picture"), regular(14.0), if r3.hovered() { TEXT } else { ACCENT });
        if r3.clicked() {
            self.set_image(sample::sample_image(), tr("Sample").into(), tr("Built-in").into(), None, false);
        }
        ui.painter().text(
            pos2(c.x, full.bottom() - 26.0),
            Align2::CENTER_CENTER,
            tr("Ctrl+V pastes an image  ·  Ctrl+O opens one  ·  Ctrl+P makes a code snippet"),
            regular(12.5),
            Color32::from_gray(0x80),
        );
    }

    fn toggle_pop(&mut self, p: Pop, at: Pos2) {
        if self.pop_just_closed.take() == Some(p) {
            // this press already closed it; don't reopen on release
            self.pop = None;
        } else if self.pop.map(|x| x.0) == Some(p) {
            self.pop = None;
        } else {
            self.pop = Some((p, at));
            self.pop_opened_frame = self.frame_no;
        }
    }

    // ------------------------------------------------------------ sidebar

    fn sidebar_ui(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(rect, CornerRadius::ZERO, SIDEBAR);
        ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, Color32::from_rgb(0x1d, 0x1d, 0x22)));
        // header: the same beside a picture and beside a recording, which gives way to what
        // is opened or taken from here; while a recording is being written it stays
        let free = !self.video.locked();
        self.drag_region(ui, Rect::from_min_max(pos2(rect.left() + BUTTONS_LEFT + 102.0, rect.top()), pos2(rect.right() - 46.0, rect.top() + HEADER_H)), "side-drag");
        if round_icon_button(ui, Rect::from_center_size(rect.min + vec2(BUTTONS_LEFT + 22.0, 22.0), vec2(34.0, 34.0)), Id::new("h-open"), ic::FOLDER_OPEN, 18.0, false, None, free)
            .on_hover_text(tr("Open File (Ctrl+O)"))
            .clicked()
        {
            self.open_dialog();
        }
        let shot = round_icon_button(ui, Rect::from_center_size(rect.min + vec2(BUTTONS_LEFT + 62.0, 22.0), vec2(34.0, 34.0)), Id::new("h-shot"), ic::SELECTION_PLUS, 18.0, false, None, free);
        if shot.clicked() {
            self.start_capture(&ctx);
        }
        // the small arrow beside it: the same with a delay
        let later = round_icon_button(ui, Rect::from_center_size(rect.min + vec2(BUTTONS_LEFT + 90.0, 22.0), vec2(20.0, 20.0)), Id::new("h-shot-later"), ic::CARET_DOWN, 12.0, self.pop.map(|p| p.0) == Some(Pop::Shot), None, free);
        if later.clicked() {
            self.toggle_pop(Pop::Shot, shot.rect.left_bottom() + vec2(-18.0, 6.0));
        }
        if self.pop.is_none() {
            shot.on_hover_text(tr("Take a Screenshot (Ctrl+A)"));
            later.on_hover_text(tr("Take a Screenshot with a Delay"));
        }
        ui.painter().text(pos2(rect.left() + if BUTTONS_LEFT > 0.0 { 217.0 } else { 150.0 }, rect.top() + 22.0), Align2::CENTER_CENTER, APP_NAME, bold(15.0), TEXT);
        let mresp = round_icon_button(ui, Rect::from_center_size(rect.min + vec2(276.0, 22.0), vec2(34.0, 34.0)), Id::new("h-menu"), ic::LIST, 19.0, false, None, true);
        if mresp.clicked() {
            self.toggle_pop(Pop::Menu, mresp.rect.left_bottom() + vec2(-150.0, 6.0));
        }


        // beside a recording the panel has the tools that draw over it, what its file is and
        // the history, to go on to another recording or to a picture; what is done with a
        // picture only (its background, saving and copying it) waits until it is closed
        if self.video.open() {
            let mid = Rect::from_min_max(pos2(rect.left(), rect.top() + HEADER_H), pos2(rect.right() - 1.0, rect.bottom() - BOTTOM_H));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(mid).layout(egui::Layout::top_down(egui::Align::Min)));
            child.set_clip_rect(mid);
            egui::ScrollArea::vertical().id_salt("sidebar-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                let full_w = ui.available_width();
                ui.horizontal(|ui| {
                    ui.add_space(11.0);
                    ui.vertical(|ui| {
                        ui.set_width(full_w - 22.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        ui.add_space(6.0);
                        self.tools_section(ui);
                        self.film_section(ui);
                        self.history_section(ui);
                        ui.add_space(14.0);
                    });
                });
            });
            // the bottom bar, as a picture has it: Save at the left, in blue, and at the
            // right the list of what can be made of the recording; nothing is copied yet
            let bot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - BOTTOM_H), pos2(rect.right() - 1.0, rect.bottom()));
            ui.painter().rect_filled(bot, CornerRadius::ZERO, SIDEBAR);
            ui.painter().hline(bot.x_range(), bot.top(), Stroke::new(1.0, Color32::from_rgb(0x1f, 0x1f, 0x24)));
            let cy = bot.center().y;
            let save = Rect::from_center_size(pos2(rect.left() + 61.0, cy), vec2(88.0, 44.0));
            if self.video.locked() {
                // while it is written, the button gives it up
                if pill_button(ui, save, Id::new("b-film-stop"), "", Some(ic::X), BTN, BTN_HOVER, 22.0).on_hover_text(tr("Cancel")).clicked() {
                    self.video.cancel_saving();
                }
            } else if pill_button(ui, save, Id::new("b-film-save"), "", Some(ic::DOWNLOAD_SIMPLE), ACCENT, ACCENT_HOVER, 22.0).on_hover_text(tr("Save the Recording (Ctrl+S)")).clicked() {
                let event = self.video.ask_save();
                self.video_event(&ctx, event);
            }
            let export = Rect::from_center_size(pos2(rect.left() + 257.0, cy), vec2(44.0, 44.0));
            self.export_at = pos2(export.right(), export.top() - 6.0);
            let lit = self.pop.map(|p| p.0) == Some(Pop::Export);
            if pill_button(ui, export, Id::new("b-film-export"), "", Some(ic::EXPORT), if lit { BTN_HOVER } else { BTN }, BTN_HOVER, 22.0).on_hover_text(tr("Export")).clicked() && !self.video.locked() && self.crop_mode.is_none() {
                self.toggle_pop(Pop::Export, self.export_at);
            }
            return;
        }
        // scrolling middle
        let mid = Rect::from_min_max(pos2(rect.left(), rect.top() + HEADER_H), pos2(rect.right() - 1.0, rect.bottom() - BOTTOM_H));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(mid).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(mid);
        egui::ScrollArea::vertical().id_salt("sidebar-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let full_w = ui.available_width();
            ui.horizontal(|ui| {
                ui.add_space(11.0);
                ui.vertical(|ui| {
                    ui.set_width(full_w - 22.0);
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    ui.add_space(6.0);
                    self.tools_section(ui);
                    self.background_section(ui);
                    self.image_options_section(ui);
                    self.file_section(ui);
                    self.history_section(ui);
                    ui.add_space(14.0);
                });
            });
        });

        // bottom bar
        let bot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - BOTTOM_H), pos2(rect.right() - 1.0, rect.bottom()));
        ui.painter().rect_filled(bot, CornerRadius::ZERO, SIDEBAR);
        ui.painter().hline(bot.x_range(), bot.top(), Stroke::new(1.0, Color32::from_rgb(0x1f, 0x1f, 0x24)));
        let cy = bot.center().y;
        if pill_button(ui, Rect::from_center_size(pos2(rect.left() + 61.0, cy), vec2(88.0, 44.0)), Id::new("b-save"), "", Some(ic::DOWNLOAD_SIMPLE), ACCENT, ACCENT_HOVER, 22.0)
            .on_hover_text(tr("Save Image (Ctrl+S)"))
            .clicked()
        {
            self.save_as();
        }
        if pill_button(ui, Rect::from_center_size(pos2(rect.left() + 170.0, cy), vec2(88.0, 44.0)), Id::new("b-copy"), "", Some(ic::COPY), BTN, BTN_HOVER, 22.0)
            .on_hover_text(tr("Copy to Clipboard (Ctrl+C)"))
            .clicked()
        {
            self.copy_image();
        }
        if pill_button(ui, Rect::from_center_size(pos2(rect.left() + 257.0, cy), vec2(44.0, 44.0)), Id::new("b-share"), "", Some(ic::EXPORT), BTN, BTN_HOVER, 22.0)
            .on_hover_text(tr("Open in another app (Ctrl+M)"))
            .clicked()
        {
            self.share();
        }
    }

    fn tools_section(&mut self, ui: &mut Ui) {
        section_title(ui, tr("Annotation Tools"));
        let w = ui.available_width();
        let (grid, _) = ui.allocate_exact_size(vec2(w, 147.0), Sense::hover());
        let glyphs = [ic::CURSOR, ic::PENCIL_SIMPLE, ic::TEXT_AA, ic::LINE_SEGMENT, ic::ARROW_UP_RIGHT, ic::SQUARE, ic::CIRCLE, ic::HIGHLIGHTER, ic::CHECKERBOARD, ic::NUMBER_CIRCLE_ONE];
        let step = (w - 40.0) / 4.0;
        // over a recording: the tools that work on the picture under them, or add to the
        // sheet or take from it, are not for the clear sheet that lies on it
        let video = self.video.open();
        for (i, t) in Tool::GRID.iter().enumerate() {
            let (col, row) = (i % 5, i / 5);
            let c = pos2(grid.left() + 20.0 + col as f32 * step, grid.top() + 24.5 + row as f32 * 49.0);
            let r = Rect::from_center_size(c, vec2(40.0, 40.0));
            let resp = round_icon_button(ui, r, Id::new(("tool", i)), glyphs[i], 19.0, self.tool == *t && self.cut.is_none(), None, true);
            if resp.clicked() {
                self.set_tool(*t);
            }
            // the letters S, O and I are the recording's there
            let keys = if video { t.key_hint().split(" / ").next().unwrap_or_default() } else { t.key_hint() };
            resp.on_hover_text(format!("{} ({})", tr(t.name()), keys));
        }
        // the third row adds something at once instead of choosing a tool
        let c = pos2(grid.left() + 20.0, grid.top() + 24.5 + 2.0 * 49.0);
        let resp = round_icon_button(ui, Rect::from_center_size(c, vec2(40.0, 40.0)), Id::new("tool-insert"), ic::IMAGE, 19.0, false, None, !video);
        if resp.clicked() {
            self.insert_image_dialog();
        }
        resp.on_hover_text(tr("Insert Image (I)"));
        let c = pos2(grid.left() + 20.0 + step, grid.top() + 24.5 + 2.0 * 49.0);
        let resp = round_icon_button(ui, Rect::from_center_size(c, vec2(40.0, 40.0)), Id::new("tool-cut"), ic::SCISSORS, 19.0, self.cut.is_some(), None, !video);
        if resp.clicked() {
            self.toggle_cut();
        }
        resp.on_hover_text(tr("Cut Out (X)"));
        let c = pos2(grid.left() + 20.0 + 2.0 * step, grid.top() + 24.5 + 2.0 * 49.0);
        let resp = round_icon_button(ui, Rect::from_center_size(c, vec2(40.0, 40.0)), Id::new("tool-heal"), ic::BANDAIDS, 19.0, self.tool == Tool::Heal && self.cut.is_none(), None, !video);
        if resp.clicked() {
            self.set_tool(Tool::Heal);
        }
        resp.on_hover_text(format!("{} ({})", tr(Tool::Heal.name()), Tool::Heal.key_hint()));
        // options for the current tool
        let tool = self.tool;
        // a text that is being written, and any drawn object that is selected, has the options
        // of its own tool, and they show what the object itself has
        let target = self.option_target();
        let own = target.and_then(|i| self.shapes.get(i));
        let opts = own.and_then(options_tool).unwrap_or(tool);
        let dimmed = matches!(opts, Tool::Select | Tool::Censor | Tool::Heal);
        let palette: Vec<Color32> = match opts {
            Tool::Text | Tool::Number => TEXT_PALETTE.to_vec(),
            Tool::Highlighter => HL_PALETTE.to_vec(),
            _ => PALETTE.to_vec(),
        };
        let (row, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
        let cur = own.and_then(shape_color).unwrap_or(self.tool_color[opts as usize]);
        let (own_fill, own_outline, own_font) = match own {
            Some(Shape::Text { fill, outline, font, .. }) => (*fill, *outline, *font),
            _ => (self.text_fill, self.text_outline, self.text_font),
        };
        let shape_fill = match own {
            Some(Shape::Rect { fill, .. } | Shape::Oval { fill, .. }) => *fill,
            _ => self.shape_fill,
        };
        let (num_fill, num_border) = match own {
            Some(Shape::Number { fill, border, .. }) => (*fill, *border),
            _ => (self.num_fill, self.num_border),
        };
        // a highlighter's stroke keeps its colour made see-through
        let see_through = matches!(own, Some(Shape::Highlight { .. }));
        for (i, c) in palette.iter().enumerate() {
            let center = pos2(row.left() + 18.0 + i as f32 * 40.0, row.center().y);
            let shown = if opts == Tool::Highlighter { soft(*c) } else { *c };
            let sel = !dimmed && (cur == *c || see_through && cur == hl_color(*c));
            if color_dot(ui, center, 12.0, Id::new(("pal", i)), shown, sel, !dimmed).clicked() {
                let c = *c;
                if tool != Tool::Select {
                    self.tool_color[tool as usize] = c;
                }
                if target.is_some() {
                    self.restyle(|s| set_shape_color(s, c));
                } else {
                    self.apply_to_selected(|s| set_shape_color(s, c));
                }
            }
        }
        let more_c = pos2(row.left() + 18.0 + 6.0 * 40.0, row.center().y);
        let mr = three_dots_icon(ui, more_c, Id::new("pal-more"), !dimmed);
        if mr.clicked() {
            self.toggle_pop(Pop::Custom(ColorTarget::Tool), mr.rect.left_bottom() + vec2(-120.0, 4.0));
        }
        mr.on_hover_text(tr("Custom colour"));
        let (srow, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
        // for the censor the slider is the strength: how large the squares are. It sets it for
        // the blocks to come and for the block just drawn. For the Text tool it is how large
        // the letters are, of the texts to come and of the one being written. With Select it
        // shows and sets what the selected object has: the squares of a censor block, the line
        // of a stroke, a line, an arrow, a rectangle or an oval, how large a marker or the
        // letters of a text are
        let sized_i = self.size_target();
        let px = 1.0 / self.disp_scale;
        let writing = sized_i.is_some() && sized_i == self.editing_text;
        let mut v = match sized_i.and_then(|i| self.shapes.get(i)).and_then(|s| slider_size(s, px)) {
            Some(own) if tool == Tool::Select || writing => own,
            _ if tool == Tool::Text => text_slider(self.text_size),
            _ => self.tool_size[tool as usize],
        };
        let sized = tool != Tool::Select || sized_i.is_some();
        // the frame the button is let go on still belongs to the pull
        if !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
            self.size_pull = false;
        }
        if slider(ui, Rect::from_min_max(pos2(srow.left() + 2.0, srow.top()), pos2(srow.right() - 2.0, srow.bottom())), Id::new("size"), &mut v, SIZE_MIN, SIZE_MAX, sized) {
            if tool == Tool::Text || writing {
                // what the next text is written with, as the buttons by the text set it
                self.text_size = text_points(v);
            } else if tool != Tool::Select {
                self.tool_size[tool as usize] = v;
            }
            // the slider shows what an object has worked back from it, which is not to the
            // last digit what it was set from: only a real change counts
            let change = sized_i.and_then(|i| {
                let s = self.shapes.get(i)?;
                let (was, now) = (slider_sets(s)?, sized_by_slider(s, v, px)?);
                ((now - was).abs() > 0.01).then_some((i, now))
            });
            if let Some((i, now)) = change {
                // one pull of the slider is one step back, however far it goes; a text being
                // written is already remembered
                if !self.size_pull {
                    self.size_pull = true;
                    if !writing {
                        self.push_undo();
                    }
                }
                if let Some(s) = self.shapes.get_mut(i) {
                    // a turned text keeps the place where it starts
                    edit_text(s, |s| set_by_slider(s, now));
                    self.dirty = true;
                }
            }
        }
        match opts {
            Tool::Rect | Tool::Oval => {
                ui.add_space(4.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                if self.fill_button(ui, r, "fill", tr("Fill"), ic::PAINT_BUCKET, shape_fill).clicked() {
                    self.toggle_pop(Pop::FillPick(FillTarget::Shape), r.left_bottom() + vec2(-6.0, 6.0));
                }
                ui.add_space(6.0);
            }
            Tool::Number => {
                ui.add_space(4.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                let half = (r.width() - 8.0) / 2.0;
                let r1 = Rect::from_min_size(r.min, vec2(half, r.height()));
                let r2 = Rect::from_min_size(r.min + vec2(half + 8.0, 0.0), vec2(half, r.height()));
                let (f, b) = (num_fill, num_border);
                if self.fill_button(ui, r1, "nfill", tr("Fill"), ic::PAINT_BUCKET, f).clicked() {
                    self.toggle_pop(Pop::FillPick(FillTarget::NumFill), r1.left_bottom() + vec2(-6.0, 6.0));
                }
                if self.fill_button(ui, r2, "nborder", tr("Border"), ic::SQUARE_HALF, b).clicked() {
                    self.toggle_pop(Pop::FillPick(FillTarget::NumBorder), r2.left_bottom() + vec2(-150.0, 6.0));
                }
                ui.add_space(6.0);
            }
            Tool::Text => {
                ui.add_space(4.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                let r1 = Rect::from_min_size(r.min, vec2(52.0, 40.0));
                let r2 = Rect::from_min_size(r.min + vec2(58.0, 0.0), vec2(52.0, 40.0));
                let r3 = Rect::from_min_max(pos2(r.left() + 116.0, r.top()), r.max);
                let (f, o) = (own_fill, own_outline);
                if self.fill_button(ui, r1, "tfill", "", ic::PAINT_BUCKET, f).on_hover_text(tr("Background")).clicked() {
                    self.toggle_pop(Pop::FillPick(FillTarget::TextFill), r1.left_bottom() + vec2(-6.0, 6.0));
                }
                if self.fill_button(ui, r2, "toutline", "", ic::SQUARE_HALF, o).on_hover_text(tr("Outline")).clicked() {
                    self.toggle_pop(Pop::FillPick(FillTarget::TextOutline), r2.left_bottom() + vec2(-60.0, 6.0));
                }
                let fr = ui.interact(r3, Id::new("tfont"), Sense::click());
                ui.painter().rect_filled(r3, CornerRadius::same(8), if fr.hovered() { BTN_HOVER } else { BTN });
                ui.painter().text(pos2(r3.left() + 10.0, r3.center().y), Align2::LEFT_CENTER, own_font.label(), regular(15.0), TEXT);
                icon(ui, pos2(r3.right() - 18.0, r3.center().y), ic::CARET_DOWN, 15.0, TEXT);
                if fr.clicked() {
                    self.toggle_pop(Pop::TextFont, r3.left_bottom() + vec2(0.0, 4.0));
                }
                ui.add_space(6.0);
            }
            _ => {}
        }
        let (sep, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
        self.options_rect = Rect::from_min_max(row.min, sep.right_top());
        ui.painter().hline(sep.x_range(), sep.center().y, Stroke::new(1.0, SEP));
    }

    fn fill_button(&self, ui: &mut Ui, r: Rect, id: &str, label: &str, glyph: &str, color: Color32) -> egui::Response {
        let resp = ui.interact(r, Id::new(id), Sense::click());
        if color.a() == 0 {
            checker(ui, r, 10.0, 8);
        } else {
            ui.painter().rect_filled(r, CornerRadius::same(8), color);
        }
        if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(8), Color32::from_white_alpha(20));
        }
        let lum = color.r() as f32 * 0.3 + color.g() as f32 * 0.59 + color.b() as f32 * 0.11;
        let fg = if color.a() == 0 || lum > 150.0 { Color32::BLACK } else { TEXT };
        if label.is_empty() {
            icon(ui, r.center(), glyph, 17.0, fg);
        } else {
            let g = ui.painter().layout_no_wrap(label.to_string(), bold(15.0), fg);
            let total = 22.0 + g.size().x;
            let x0 = r.center().x - total / 2.0;
            icon(ui, pos2(x0 + 8.0, r.center().y), glyph, 15.0, fg);
            ui.painter().galley(pos2(x0 + 22.0, r.center().y - g.size().y / 2.0), g, fg);
        }
        resp
    }

    /// The object the size slider acts on, if there is one: the text being written; with the
    /// Select tool the selected object, unless it is a picture; with the Censor tool the block
    /// drawn last, while it is still the top one.
    fn size_target(&self) -> Option<usize> {
        let i = match (self.editing_text, self.tool) {
            (Some(i), _) => i,
            (None, Tool::Select) => self.selected?,
            (None, Tool::Censor) => self.fresh_censor.filter(|i| i + 1 == self.shapes.len())?,
            _ => return None,
        };
        let s = self.shapes.get(i)?;
        (slider_sets(s).is_some() && (self.tool == Tool::Select || self.editing_text == Some(i) || matches!(s, Shape::Censor { .. }))).then_some(i)
    }

    /// The object the options under the tools act on, if there is one: the text being written,
    /// or the text, rectangle, oval or marker selected with the Select tool.
    fn option_target(&self) -> Option<usize> {
        let i = self.editing_text.or(self.selected.filter(|_| self.tool == Tool::Select))?;
        self.shapes.get(i).and_then(options_tool).map(|_| i)
    }

    /// Changes how the object the options act on looks. A selected object is remembered for
    /// undo first; the text being written was when the writing began.
    fn restyle(&mut self, change: impl FnOnce(&mut Shape)) {
        let Some(i) = self.option_target() else { return };
        if self.editing_text != Some(i) {
            self.push_undo();
        }
        match self.shapes.get_mut(i) {
            // a turned text keeps the place where it starts
            Some(s @ Shape::Text { .. }) => edit_text(s, change),
            Some(s) => change(s),
            None => return,
        }
        self.dirty = true;
    }

    fn apply_to_selected(&mut self, f: impl Fn(&mut Shape)) {
        if let Some(i) = self.selected.or(self.editing_text) {
            if let Some(s) = self.shapes.get_mut(i) {
                f(s);
                self.dirty = true;
            }
        }
    }

    fn background_section(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 77.0), Sense::hover());
        let half = (w - 8.0) / 2.0;
        let modes = [(BgMode::None, tr("None")), (BgMode::Solid, tr("Solid")), (BgMode::Gradient, tr("Gradient")), (BgMode::Image, tr("Image"))];
        for (i, (m, label)) in modes.iter().enumerate() {
            let (cx, cy) = (i % 2, i / 2);
            let br = Rect::from_min_size(pos2(r.left() + cx as f32 * (half + 8.0), r.top() + cy as f32 * 44.0), vec2(half, 33.0));
            let sel = self.settings.mode == *m;
            let (fill, hover) = if sel { (BTN_SEL, BTN_SEL) } else { (BTN, BTN_HOVER) };
            if pill_button(ui, br, Id::new(("bgmode", i)), label, None, fill, hover, 8.0).clicked() {
                self.settings.mode = *m;
                self.dirty = true;
            }
        }
        ui.add_space(4.0);
        match self.settings.mode {
            BgMode::None => {}
            BgMode::Solid => {
                section_title(ui, tr("Solid Color Background"));
                let (card, _) = ui.allocate_exact_size(vec2(w, 166.0), Sense::hover());
                ui.painter().rect_filled(card, CornerRadius::same(12), CARD);
                for i in 0..15 {
                    let (col, row) = (i % 5, i / 5);
                    let c = pos2(card.left() + 34.0 + col as f32 * 52.0, card.top() + 30.0 + row as f32 * 52.0);
                    if i < 14 {
                        let color = SOLID_PALETTE[i];
                        let sel = self.settings.solid == color;
                        if color_dot(ui, c, 20.0, Id::new(("solid", i)), color, sel, true).clicked() {
                            self.settings.solid = color;
                            self.dirty = true;
                        }
                    } else {
                        let resp = rainbow_dot(ui, c, 20.0, Id::new("solid-custom"));
                        if !SOLID_PALETTE.contains(&self.settings.solid) {
                            ui.painter().circle_stroke(c, 22.0, Stroke::new(2.0, TEXT));
                        }
                        if resp.on_hover_text(tr("Custom colour")).clicked() {
                            self.toggle_pop(Pop::Custom(ColorTarget::Solid), c + vec2(-200.0, 26.0));
                        }
                    }
                }
                ui.add_space(4.0);
            }
            BgMode::Gradient => {
                let head = section_title(ui, tr("Gradient Background"));
                let sw = round_icon_button(ui, Rect::from_center_size(pos2(head.right() - 51.0, head.center().y + 2.0), vec2(30.0, 30.0)), Id::new("g-swap"), ic::ARROWS_LEFT_RIGHT, 17.0, false, None, true);
                if sw.on_hover_text(tr("Swap colours")).clicked() {
                    std::mem::swap(&mut self.settings.grad.a, &mut self.settings.grad.b);
                    self.dirty = true;
                }
                let pr = round_icon_button(ui, Rect::from_center_size(pos2(head.right() - 17.0, head.center().y + 2.0), vec2(30.0, 30.0)), Id::new("g-presets"), ic::SQUARES_FOUR, 18.0, false, None, true);
                if pr.on_hover_text(tr("Presets")).clicked() {
                    self.toggle_pop(Pop::GradPresets, head.right_bottom() + vec2(-240.0, 4.0));
                }
                let (card, _) = ui.allocate_exact_size(vec2(w, 166.0), Sense::hover());
                ui.painter().rect_filled(card, CornerRadius::same(12), CARD);
                self.gradient_card(ui, card);
                ui.add_space(4.0);
            }
            BgMode::Image => {
                let head = section_title(ui, tr("Image Background"));
                let pr = round_icon_button(ui, Rect::from_center_size(pos2(head.right() - 17.0, head.center().y + 2.0), vec2(30.0, 30.0)), Id::new("i-presets"), ic::SQUARES_FOUR, 18.0, false, None, true);
                if pr.on_hover_text(tr("Presets")).clicked() {
                    self.toggle_pop(Pop::ImagePresets, head.right_bottom() + vec2(-240.0, 4.0));
                }
                let rows = card_rows(ui, &[44.0, 124.0]);
                let sel = ui.interact(rows[0], Id::new("i-select"), Sense::click());
                if sel.hovered() {
                    ui.painter().rect_filled(rows[0], CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 }, Color32::from_white_alpha(10));
                }
                let g = ui.painter().layout_no_wrap(tr("Select Image").into(), bold(15.0), TEXT);
                let x0 = rows[0].center().x - (g.size().x + 22.0) / 2.0;
                icon(ui, pos2(x0 + 8.0, rows[0].center().y), ic::IMAGE, 15.0, TEXT);
                ui.painter().galley(pos2(x0 + 22.0, rows[0].center().y - g.size().y / 2.0), g, TEXT);
                if sel.clicked() {
                    self.pick_bg_image();
                }
                let prev = rows[1].shrink2(vec2(12.0, 11.0));
                self.ensure_bg_preview(ui.ctx());
                if let Some((_, t)) = &self.bg_preview_tex {
                    let ts = t.resolution_vec2();
                    let s = (prev.width() / ts.x).max(prev.height() / ts.y);
                    let uvw = (prev.width() / (ts.x * s)).min(1.0);
                    let uvh = (prev.height() / (ts.y * s)).min(1.0);
                    let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(uvw, uvh));
                    ui.painter().add(egui::Shape::Rect(egui::epaint::RectShape::filled(prev, CornerRadius::same(10), Color32::WHITE).with_texture(t.id(), uv)));
                }
                ui.add_space(4.0);
            }
        }
    }

    fn ensure_bg_preview(&mut self, ctx: &egui::Context) {
        let Some(img) = &self.settings.bg_image else { return };
        let key = Arc::as_ptr(img) as usize;
        if self.bg_preview_tex.as_ref().map(|(k, _)| *k) == Some(key) {
            return;
        }
        let small = image::imageops::thumbnail(img.as_ref(), 520, 300);
        let ci = egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw());
        self.bg_preview_tex = Some((key, ctx.load_texture("bgpreview", ci, egui::TextureOptions::LINEAR)));
    }

    fn gradient_card(&mut self, ui: &mut Ui, card: Rect) {
        // angle dial
        let dc = pos2(card.left() + 52.0, card.top() + 58.0);
        let dr = 38.0;
        let enabled = self.settings.grad.kind != GradKind::Radial;
        let a = if enabled { 255 } else { 110 };
        let p = ui.painter();
        p.circle_filled(dc, dr, Color32::from_rgba_unmultiplied(0x2e, 0x2e, 0x32, a));
        p.circle_stroke(dc, dr - 1.0, Stroke::new(3.0, Color32::from_rgba_unmultiplied(0x5b, 0x5b, 0x5e, a)));
        for k in 0..4 {
            let ang = k as f32 * std::f32::consts::FRAC_PI_2;
            let v = vec2(ang.cos(), ang.sin());
            p.line_segment([dc + v * (dr - 12.0), dc + v * (dr - 8.0)], Stroke::new(1.5, Color32::from_rgba_unmultiplied(0x90, 0x90, 0x94, a)));
        }
        let ang = self.settings.grad.angle.to_radians();
        let kp = dc + vec2(ang.cos(), ang.sin()) * (dr - 1.0);
        p.circle_filled(kp, 10.0, Color32::from_rgba_unmultiplied(0xd2, 0xd2, 0xd2, a));
        let dresp = ui.interact(Rect::from_center_size(dc, Vec2::splat(dr * 2.0 + 20.0)), Id::new("g-dial"), if enabled { Sense::click_and_drag() } else { Sense::hover() });
        if enabled && (dresp.dragged() || dresp.clicked()) {
            if let Some(pp) = dresp.interact_pointer_pos() {
                let v = pp - dc;
                let mut deg = v.y.atan2(v.x).to_degrees();
                if deg < 0.0 {
                    deg += 360.0;
                }
                if ui.input(|i| i.modifiers.shift) {
                    deg = (deg / 15.0).round() * 15.0;
                }
                self.settings.grad.angle = deg.round() % 360.0;
                self.dirty = true;
            }
        }
        // type toggles
        let tg = Rect::from_min_size(pos2(card.left() + 102.0, card.top() + 15.0), vec2(160.0, 34.0));
        ui.painter().rect_filled(tg, CornerRadius::same(8), Color32::from_rgb(0x51, 0x51, 0x55));
        let kinds = [(GradKind::Linear, ic::GRADIENT, tr("Linear")), (GradKind::Radial, ic::CIRCLE, tr("Radial")), (GradKind::Conic, ic::SUN, tr("Conic"))];
        for (i, (k, g, name)) in kinds.iter().enumerate() {
            let br = Rect::from_min_size(pos2(tg.left() + 3.0 + i as f32 * 51.5, tg.top() + 3.0), vec2(50.0, 28.0));
            let resp = ui.interact(br, Id::new(("gkind", i)), Sense::click());
            if self.settings.grad.kind == *k {
                ui.painter().rect_filled(br, CornerRadius::same(6), Color32::from_rgb(0x7a, 0x7a, 0x7e));
                ui.painter().rect_stroke(br, CornerRadius::same(6), Stroke::new(1.0, Color32::from_rgb(0xa0, 0xa0, 0xa4)), StrokeKind::Inside);
            } else if resp.hovered() {
                ui.painter().rect_filled(br, CornerRadius::same(6), Color32::from_white_alpha(15));
            }
            icon(ui, br.center(), g, 16.0, TEXT);
            if resp.on_hover_text(*name).clicked() {
                self.settings.grad.kind = *k;
                self.dirty = true;
            }
        }
        // angle box
        let ab = Rect::from_min_size(pos2(card.left() + 102.0, card.top() + 64.0), vec2(62.0, 32.0));
        ui.painter().rect_filled(ab, CornerRadius::same(6), Color32::from_rgba_unmultiplied(0x1d, 0x1d, 0x20, a));
        ui.painter().text(ab.center(), Align2::CENTER_CENTER, format!("{}°", self.settings.grad.angle as i32), semibold(14.0), Color32::from_rgba_unmultiplied(255, 255, 255, a));
        let abr = ui.interact(ab, Id::new("g-anglebox"), if enabled { Sense::click() } else { Sense::hover() });
        if abr.clicked() {
            self.settings.grad.angle = (self.settings.grad.angle + 45.0) % 360.0;
            self.dirty = true;
        }
        abr.on_hover_text(tr("Click to turn by 45°, or drag the dial"));
        // gradient bar
        let bar = Rect::from_min_size(pos2(card.left() + 14.0, card.top() + 118.0), vec2(card.width() - 28.0, 36.0));
        let mut mesh = egui::Mesh::default();
        let (ca, cb) = (self.settings.grad.a, self.settings.grad.b);
        let n = 24;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let x = bar.left() + t * bar.width();
            let c = lerp_color(ca, cb, t);
            mesh.colored_vertex(pos2(x, bar.top()), c);
            mesh.colored_vertex(pos2(x, bar.bottom()), c);
        }
        for i in 0..n as u32 {
            let k = i * 2;
            mesh.add_triangle(k, k + 1, k + 2);
            mesh.add_triangle(k + 1, k + 2, k + 3);
        }
        ui.painter().add(mesh);
        cover_corners(ui, bar, 18.0, CARD);
        for (i, (x, col)) in [(bar.left() + 18.0, ca), (bar.right() - 18.0, cb)].iter().enumerate() {
            let c = pos2(*x, bar.center().y);
            let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(30.0)), Id::new(("gstop", i)), Sense::click());
            ui.painter().circle_filled(c, 14.0, *col);
            ui.painter().circle_stroke(c, 14.0, Stroke::new(1.5, Color32::WHITE));
            let lum = col.r() as f32 * 0.3 + col.g() as f32 * 0.59 + col.b() as f32 * 0.11;
            icon(ui, c, ic::PENCIL_SIMPLE, 14.0, if lum > 150.0 { Color32::BLACK } else { TEXT });
            if resp.on_hover_text(tr("Change colour")).clicked() {
                let t = if i == 0 { ColorTarget::GradA } else { ColorTarget::GradB };
                self.toggle_pop(Pop::Custom(t), c + vec2(-110.0, 20.0));
            }
        }
    }

    fn image_options_section(&mut self, ui: &mut Ui) {
        section_title(ui, tr("Image Options"));
        let none = self.settings.mode == BgMode::None;
        let heights: Vec<f32> = if none { vec![55.0; 4] } else { vec![55.0; 7] };
        let rows = card_rows(ui, &heights);
        let mut i = 0;
        let p = stepper_row(ui, rows[i], "pad", tr("Padding"), self.settings.padding, 0, 75, 5, !none);
        if p != self.settings.padding {
            self.settings.padding = p;
            self.dirty = true;
        }
        i += 1;
        if !none {
            let r = stepper_row(ui, rows[i], "radius", tr("Corner Radius"), self.settings.radius, 0, 50, 1, true);
            if r != self.settings.radius {
                self.settings.radius = r;
                self.dirty = true;
            }
            i += 1;
            let row = rows[i];
            row_label(ui, row, tr("Aspect Ratio"), true);
            let ar = Rect::from_min_max(pos2(row.right() - 120.0, row.top() + 8.0), pos2(row.right() - 8.0, row.bottom() - 8.0));
            let resp = ui.interact(ar, Id::new("aspect"), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(ar, CornerRadius::same(8), Color32::from_white_alpha(12));
            }
            ui.painter().text(pos2(ar.right() - 34.0, row.center().y), Align2::RIGHT_CENTER, tr(ASPECTS[self.settings.aspect].0), regular(14.0), TEXT);
            icon(ui, pos2(ar.right() - 16.0, row.center().y), ic::CARET_DOWN, 15.0, TEXT);
            if resp.clicked() {
                self.toggle_pop(Pop::Aspect, ar.left_bottom() + vec2(-10.0, 4.0));
            }
            i += 1;
            let row = rows[i];
            row_label(ui, row, tr("Shadow"), true);
            let mut v = self.settings.shadow as f32;
            let sr = Rect::from_min_max(pos2(row.right() - 128.0, row.top()), pos2(row.right() - 42.0, row.bottom()));
            if slider(ui, sr, Id::new("shadow"), &mut v, 0.0, 10.0, true) {
                let nv = v.round() as i32;
                if nv != self.settings.shadow {
                    self.settings.shadow = nv;
                    self.dirty = true;
                }
            }
            ui.painter().text(pos2(row.right() - 24.0, row.center().y), Align2::CENTER_CENTER, self.settings.shadow.to_string(), regular(14.0), DIM);
            i += 1;
        }
        let row = rows[i];
        row_label(ui, row, tr("Auto Balance"), true);
        let mut ab = self.settings.auto_balance;
        if switch(ui, pos2(row.right() - 14.0, row.center().y), Id::new("autobal"), &mut ab)
            .on_hover_text(tr("Even out the plain margins around the screenshot"))
            .clicked()
        {
            self.settings.auto_balance = ab;
            self.dirty = true;
        }
        i += 1;
        let row = rows[i];
        row_label(ui, row, tr("Rotation"), true);
        if small_round(ui, pos2(row.right() - 70.0, row.center().y), Id::new("rot-l"), ic::ARROW_COUNTER_CLOCKWISE, true).on_hover_text(tr("Rotate left")).clicked() {
            self.rotate(false);
        }
        if small_round(ui, pos2(row.right() - 30.0, row.center().y), Id::new("rot-r"), ic::ARROW_CLOCKWISE, true).on_hover_text(tr("Rotate right")).clicked() {
            self.rotate(true);
        }
        i += 1;
        let row = rows[i];
        row_label(ui, row, tr("Canvas Colour"), true);
        self.sheet_buttons(ui, row.right() - 14.0, row.center().y);
        ui.add_space(6.0);
    }

    fn file_section(&mut self, ui: &mut Ui) {
        let size = format!("{}×{}", self.layout.out_w, self.layout.out_h);
        file_rows(ui, &self.file_name, &self.file_location, self.file_dir.as_deref(), tr("Output size"), &size);
    }

    /// The same of the recording on the screen: its file, where it lies, and how large and
    /// how long it is as it was made, whatever is cut out of it here.
    fn film_section(&mut self, ui: &mut Ui) {
        let Some((path, length, weight)) = self.video.about() else { return };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // a recording made here lies in the history, as a screenshot does: it has no folder
        // of its own to show until it is saved somewhere
        let ours = self.history_root.as_ref().is_some_and(|root| path.starts_with(root));
        let dir = path.parent().filter(|d| !ours && d.is_dir());
        let location = if ours { tr("Screen Recording").to_string() } else { path.parent().map(|d| d.display().to_string()).unwrap_or_default() };
        let [w, h] = self.video.size().unwrap_or_default();
        let mut what = format!("{w}×{h}  ·  {length}");
        if weight > 0 {
            what = format!("{what}  ·  {}", crate::models::human_size(weight));
        }
        file_rows(ui, &name, &location, dir, tr("Size and Length"), &what);
    }

    // ------------------------------------------------------------ history: the list and the window

    /// The newest projects of the history, to go from one to another with a click; the rest
    /// are in the History window.
    fn history_section(&mut self, ui: &mut Ui) {
        if self.history_root.is_none() || self.history.is_empty() {
            return;
        }
        let ctx = ui.ctx().clone();
        section_title(ui, tr("History"));
        // a recording that is being written stays on the screen until it is
        let locked = self.video.locked();
        let shown: Vec<history::Entry> = self.history.iter().take(history::RECENT).cloned().collect();
        let mut heights = vec![54.0; shown.len()];
        heights.push(42.0);
        let rows = card_rows(ui, &heights);
        let (now, offset) = (history::now(), history::local_offset());
        let mut open: Option<String> = None;
        let mut delete: Option<String> = None;
        // the question of a row is taken back by a click anywhere else, and is not asked of
        // a project that is no longer in the list
        if let Some(asked) = self.history_ask.clone() {
            let row = shown.iter().zip(&rows).find(|(e, _)| e.id == asked).map(|(_, row)| *row);
            if locked || row.is_none_or(|row| ui.input(|i| i.pointer.any_pressed()) && !ui.rect_contains_pointer(row)) {
                self.history_ask = None;
            }
        }
        for (e, row) in shown.iter().zip(&rows) {
            if !ui.is_rect_visible(*row) {
                continue;
            }
            let current = self.open_ids().first() == Some(&e.id.as_str());
            let (name, tex, film) = self.history_card(&ctx, &e.id);
            if self.history_ask.as_deref() == Some(e.id.as_str()) {
                // the row asks, in place of its name and its time, and waits for the answer
                let _ = ui.interact(*row, Id::new(("history-row", &e.id)), Sense::hover());
                ui.painter().rect_filled(row.shrink2(vec2(4.0, 4.0)), CornerRadius::same(9), Color32::from_white_alpha(10));
                let pic = Rect::from_min_size(pos2(row.left() + 10.0, row.center().y - 19.0), vec2(58.0, 38.0));
                paint_thumb(ui, pic, tex, 6);
                if film {
                    film_mark(ui, pic, 8.0);
                }
                let x = pic.right() + 10.0;
                let question = fit_tail(ui, tr("Delete from the history?"), regular(12.5), row.right() - 12.0 - x);
                ui.painter().text(pos2(x, row.center().y - 12.0), Align2::LEFT_CENTER, question, regular(12.5), TEXT);
                let mut left = x;
                for (word, key, fill, hover) in [(tr("Delete"), "history-row-yes", Color32::from_rgb(0xc0, 0x1c, 0x28), Color32::from_rgb(0xd6, 0x2c, 0x38)), (tr("Cancel"), "history-row-no", BTN, BTN_HOVER)] {
                    let galley = ui.painter().layout_no_wrap(word.to_string(), bold(12.0), TEXT);
                    let pill = Rect::from_min_size(pos2(left, row.center().y), vec2(galley.size().x + 20.0, 22.0));
                    let resp = ui.interact(pill, Id::new((key, &e.id)), Sense::click());
                    ui.painter().rect_filled(pill, CornerRadius::same(11), if resp.hovered() { hover } else { fill });
                    ui.painter().galley(pill.center() - galley.size() / 2.0, galley, TEXT);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        if key == "history-row-yes" {
                            delete = Some(e.id.clone());
                        }
                        self.history_ask = None;
                    }
                    left = pill.right() + 6.0;
                }
                continue;
            }
            let resp = ui.interact(*row, Id::new(("history-row", &e.id)), if current || locked { Sense::hover() } else { Sense::click() });
            let lit = row.shrink2(vec2(4.0, 4.0));
            if current {
                ui.painter().rect_filled(lit, CornerRadius::same(9), ACCENT.gamma_multiply(0.35));
            } else if resp.hovered() && !locked {
                ui.painter().rect_filled(lit, CornerRadius::same(9), BTN_HOVER);
            }
            let pic = Rect::from_min_size(pos2(row.left() + 10.0, row.center().y - 19.0), vec2(58.0, 38.0));
            paint_thumb(ui, pic, tex, 6);
            if film {
                film_mark(ui, pic, 8.0);
            }
            let x = pic.right() + 10.0;
            // under the pointer the row has a bin at its right, which asks before it deletes
            let over = !locked && ui.rect_contains_pointer(*row);
            let name = fit_tail(ui, if current && !film { &self.file_name } else { &name }, regular(13.5), row.right() - if over { 46.0 } else { 12.0 } - x);
            ui.painter().text(pos2(x, row.center().y - 9.0), Align2::LEFT_CENTER, name, regular(13.5), TEXT);
            ui.painter().text(pos2(x, row.center().y + 10.0), Align2::LEFT_CENTER, history::stamp(e.created, now, offset), regular(11.5), if current { Color32::from_gray(0xd0) } else { DIM });
            if !current && !locked && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                open = Some(e.id.clone());
            }
            if over {
                let bin = Rect::from_center_size(pos2(row.right() - 26.0, row.center().y), vec2(28.0, 28.0));
                if round_icon_button(ui, bin, Id::new(("history-row-del", &e.id)), ic::TRASH, 15.0, false, None, true).on_hover_text(tr("Delete from the history")).clicked() {
                    self.history_ask = Some(e.id.clone());
                    open = None;
                }
            }
        }
        if let Some(row) = rows.last().filter(|_| !locked) {
            let resp = ui.interact(*row, Id::new("history-all"), Sense::click());
            let label = if self.history.len() > history::RECENT { trf("All History ({})…", &[&self.history.len()]) } else { tr("All History…").to_string() };
            ui.painter().text(row.center(), Align2::CENTER_CENTER, label, regular(13.5), if resp.hovered() { TEXT } else { ACCENT });
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("History (Ctrl+H)")).clicked() {
                self.open_history();
            }
        }
        if let Some(id) = delete {
            self.delete_from_history(Some(&id));
        } else if let Some(id) = open {
            self.open_project(&id);
        }
    }

    /// The History window: every project, sorted by how long ago it was made.
    fn history_ui(&mut self, ui: &mut Ui, full: Rect) {
        if !self.history_win.open {
            return;
        }
        let ctx = ui.ctx().clone();
        modal_shade(&ctx, "history-shade", full, 130);
        let w = (full.width() - 40.0).min(700.0);
        let h = (full.height() - 40.0).min(660.0);
        let rect = Rect::from_center_size(full.center(), vec2(w, h));
        let (now, offset) = (history::now(), history::local_offset());
        let entries = self.history.clone();
        let current = self.open_ids().first().map(|id| id.to_string());
        let mut close = false;
        let mut open: Option<String> = None;
        let mut ask: Option<Confirm> = None;
        let mut answer: Option<bool> = None;
        egui::Area::new(Id::new("history")).order(egui::Order::Foreground).fixed_pos(rect.min).show(&ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::click());
            let painter = ui.painter().clone();
            painter.rect_filled(r, CornerRadius::same(14), Color32::from_rgb(0x24, 0x24, 0x28));
            painter.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0, Color32::from_rgb(0x44, 0x44, 0x48)), StrokeKind::Inside);
            painter.text(pos2(r.center().x, r.top() + 24.0), Align2::CENTER_CENTER, tr("History"), bold(15.0), TEXT);
            if round_icon_button(ui, Rect::from_center_size(pos2(r.right() - 28.0, r.top() + 24.0), vec2(26.0, 26.0)), Id::new("history-x"), ic::X, 13.0, false, Some(Color32::from_rgb(0x3a, 0x3a, 0x3e)), true).clicked() {
                close = true;
            }
            let inner = Rect::from_min_max(pos2(r.left() + 18.0, r.top() + 48.0), pos2(r.right() - 18.0, r.bottom() - 14.0));
            let footer_h = 32.0;
            let list = Rect::from_min_max(inner.min, pos2(inner.right(), inner.bottom() - footer_h - 10.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)));
            child.set_clip_rect(list);
            egui::ScrollArea::vertical().id_salt("history-list").auto_shrink([false, false]).show(&mut child, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if entries.is_empty() {
                    ui.add_space(list.height() / 2.0 - 30.0);
                    ui.vertical_centered(|ui| ui.label(egui::RichText::new(tr("The history is empty.\nPictures you take, paste or open are kept here.")).font(regular(14.0)).color(DIM)));
                    return;
                }
                // room is left for the scroll bar
                let room = ui.available_width() - 12.0;
                let gap = 12.0;
                let cols = (((room + gap) / (150.0 + gap)).floor() as usize).max(1);
                let card_w = (room - gap * (cols - 1) as f32) / cols as f32;
                let pic_h = (card_w * 0.62).round();
                let card_h = pic_h + 46.0;
                for group in history::Group::ALL {
                    let of_group: Vec<&history::Entry> = entries.iter().filter(|e| history::Group::of(e.created, now, offset) == group).collect();
                    if of_group.is_empty() {
                        continue;
                    }
                    let (title, _) = ui.allocate_exact_size(vec2(room, 34.0), Sense::hover());
                    ui.painter().text(pos2(title.left(), title.center().y + 2.0), Align2::LEFT_CENTER, tr(group.title()), bold(13.5), TEXT);
                    ui.painter().text(pos2(title.right(), title.center().y + 2.0), Align2::RIGHT_CENTER, of_group.len().to_string(), regular(12.5), DIM);
                    for line in of_group.chunks(cols) {
                        let (row, _) = ui.allocate_exact_size(vec2(room, card_h + gap), Sense::hover());
                        if !ui.is_rect_visible(row) {
                            continue;
                        }
                        for (k, e) in line.iter().enumerate() {
                            let card = Rect::from_min_size(pos2(row.left() + k as f32 * (card_w + gap), row.top()), vec2(card_w, card_h));
                            let pic = Rect::from_min_size(card.min, vec2(card_w, pic_h));
                            let is_current = current.as_deref() == Some(e.id.as_str());
                            let (name, tex, film) = self.history_card(&ctx, &e.id);
                            let name = if is_current && !film { self.file_name.clone() } else { name };
                            let resp = ui.interact(card, Id::new(("history-card", &e.id)), Sense::click());
                            let over = ui.rect_contains_pointer(card);
                            paint_thumb(ui, pic, tex, 10);
                            if film {
                                film_mark(ui, pic, 13.0);
                            }
                            if is_current {
                                ui.painter().rect_stroke(pic, CornerRadius::same(10), Stroke::new(2.0, ACCENT), StrokeKind::Inside);
                            } else if over {
                                ui.painter().rect_stroke(pic, CornerRadius::same(10), Stroke::new(2.0, TEXT), StrokeKind::Inside);
                            }
                            let label = fit_tail(ui, &name, regular(13.0), card_w - 4.0);
                            ui.painter().text(pos2(card.left() + 2.0, pic.bottom() + 15.0), Align2::LEFT_CENTER, label, regular(13.0), TEXT);
                            let when = if is_current { format!("{}  ·  {}", history::stamp(e.created, now, offset), tr("open now")) } else { history::stamp(e.created, now, offset) };
                            ui.painter().text(pos2(card.left() + 2.0, pic.bottom() + 33.0), Align2::LEFT_CENTER, when, regular(11.5), if is_current { ACCENT_HOVER } else { DIM });
                            if over {
                                let bin = Rect::from_center_size(pos2(pic.right() - 20.0, pic.top() + 20.0), vec2(28.0, 28.0));
                                if round_icon_button(ui, bin, Id::new(("history-del", &e.id)), ic::TRASH, 15.0, false, Some(Color32::from_black_alpha(190)), true).on_hover_text(tr("Delete from the history")).clicked() {
                                    ask = Some(Confirm::Delete(e.id.clone(), name.clone()));
                                }
                            }
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                open = Some(e.id.clone());
                            }
                        }
                    }
                }
            });

            let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - footer_h), inner.max);
            let wide = |ui: &Ui, text: &str| (ui.painter().layout_no_wrap(text.to_string(), bold(15.0), TEXT).size().x + 34.0).max(96.0);
            match &self.history_win.confirm {
                Some(c) => {
                    let (yes, no) = (tr("Delete"), tr("Cancel"));
                    let (yes_w, no_w) = (wide(ui, yes), wide(ui, no));
                    let question = match c {
                        Confirm::Delete(_, name) => trf("Delete “{}” from the history?", &[name]),
                        Confirm::Clear => trf("Delete all {} pictures and recordings from the history? This cannot be undone.", &[&entries.len()]),
                    };
                    let galley = ui.painter().layout(question, regular(13.0), TEXT, foot.width() - yes_w - no_w - 26.0);
                    ui.painter().galley(pos2(foot.left(), foot.center().y - galley.size().y / 2.0), galley, TEXT);
                    let yes_r = Rect::from_min_max(pos2(foot.right() - yes_w, foot.top()), foot.max);
                    let no_r = Rect::from_min_max(pos2(yes_r.left() - 8.0 - no_w, foot.top()), pos2(yes_r.left() - 8.0, foot.bottom()));
                    if pill_button(ui, no_r, Id::new("history-no"), no, None, BTN, BTN_HOVER, 15.0).clicked() {
                        answer = Some(false);
                    }
                    if pill_button(ui, yes_r, Id::new("history-yes"), yes, None, Color32::from_rgb(0xc0, 0x1c, 0x28), Color32::from_rgb(0xd6, 0x2c, 0x38), 15.0).clicked() {
                        answer = Some(true);
                    }
                }
                None => {
                    let clear = tr("Clear History");
                    let clear_w = if entries.is_empty() { 0.0 } else { wide(ui, clear) };
                    let note = trf("The newest {} pictures and recordings are kept on this computer, with what is drawn on them. A recording opened from a file of its own stays where that file is.", &[&history::KEEP]);
                    let galley = ui.painter().layout(note, regular(11.5), DIM, foot.width() - clear_w - 12.0);
                    ui.painter().galley(pos2(foot.left(), foot.center().y - galley.size().y / 2.0), galley, DIM);
                    if !entries.is_empty() && pill_button(ui, Rect::from_min_max(pos2(foot.right() - clear_w, foot.top()), foot.max), Id::new("history-clear"), clear, None, BTN, BTN_HOVER, 15.0).clicked() {
                        ask = Some(Confirm::Clear);
                    }
                }
            }
        });
        if ask.is_some() {
            self.history_win.confirm = ask;
        }
        match answer {
            Some(true) => match self.history_win.confirm.take() {
                Some(Confirm::Delete(id, _)) => self.delete_from_history(Some(&id)),
                Some(Confirm::Clear) => self.delete_from_history(None),
                None => {}
            },
            Some(false) => self.history_win.confirm = None,
            None => {}
        }
        if let Some(id) = open {
            self.close_history();
            self.open_project(&id);
        } else if close {
            self.close_history();
        }
    }

    // ------------------------------------------------------------ canvas

    fn canvas_ui(&mut self, ui: &mut Ui, area: Rect) {
        let ctx = ui.ctx().clone();
        // canvas interaction first, so floating controls added later sit on top of it
        let cresp = ui.interact(area, Id::new("canvas"), Sense::click_and_drag());
        // a recording is under the sheet: it has a strip of its own to drag the window by
        let video = self.video.open();
        // window drag strip at the top, only where the picture isn't (last frame's position)
        let strip_bottom = if self.img_rect.is_positive() && self.img_rect.top() < area.top() + 40.0 { self.img_rect.top().max(area.top()) } else { area.top() + 40.0 };
        if strip_bottom > area.top() + 4.0 && !video {
            self.drag_region(ui, Rect::from_min_max(area.min, pos2(area.right() - if BUTTONS_RIGHT > 0.0 { 120.0 } else { 0.0 }, strip_bottom)), "canvas-drag");
        }

        let Some(tex) = self.texture.clone() else { return };
        let ts = vec2(self.layout.out_w as f32, self.layout.out_h as f32);
        // room around the picture, so that the handles on its edge are not on the edge of the
        // window; the crop view also keeps clear of the size above the frame and of its buttons
        let room = if self.crop_mode.is_some() {
            Rect::from_min_max(area.min + vec2(28.0, 44.0), area.max - vec2(28.0, 84.0))
        } else {
            area.shrink(20.0)
        };
        let room = Rect::from_center_size(room.center(), room.size().max(vec2(60.0, 60.0)));
        // the picture opens at its real size, one of its pixels on one pixel of the screen, and
        // is made smaller only when it does not fit
        let ppp = ctx.pixels_per_point();
        let opens_at = opening_scale(room.size(), ts, ppp);
        self.zoom_max = (4.0 / ppp / opens_at).max(5.0);
        self.zoom = self.zoom.clamp(ZOOM_MIN, self.zoom_max);
        self.disp_scale = opens_at * self.zoom;
        let size = ts * self.disp_scale;
        let center = room.center() + self.pan;
        // on whole screen pixels, or a picture at its real size comes out blurred
        let min = ((center - size / 2.0).to_vec2() * ppp).round() / ppp;
        self.img_rect = Rect::from_min_size(min.to_pos2(), size);
        self.seen_rect = self.img_rect;
        if self.sheet.a() < 255 && !video {
            // a clear sheet is shown as a chequered one, to tell it from a dark picture
            checker(ui, self.img_rect.intersect(area), 9.0, 0);
        }
        let painter = ui.painter().with_clip_rect(area);
        if video {
            // the picture of the recording, and over it the clear sheet with what is drawn:
            // the whole picture where the whole sheet would be, of which the frame is seen
            let sheet = self.sheet_rect();
            self.video.picture(&painter.with_clip_rect(area.intersect(self.img_rect)), sheet, ppp);
            // it stands still while something is done on it
            if cresp.is_pointer_button_down_on() {
                self.video.pause();
            }
            // where the picture is shown larger around the pointer, what is drawn is in the
            // picture and is larger with it: the sheet is as large as the picture is shown,
            // and lies where the part of the picture that is seen fills the frame. What is
            // drawn now is drawn on that sheet, and so is as large as it looks
            if let Some((camera, _)) = self.video.large() {
                let larger = self.img_rect.width() / (camera[2].max(1.0) * self.disp_scale.max(0.001));
                if larger.is_finite() && larger > 1.0 {
                    let scale = self.disp_scale * larger;
                    let off = vec2(camera[0] + self.layout.off[0], camera[1] + self.layout.off[1]);
                    self.img_rect = Rect::from_min_size(self.seen_rect.min - off * scale, ts * scale);
                    self.disp_scale = scale;
                }
            }
            // the censor blocks hide the picture under them: each square of the colour of
            // what is under it, the one that is being drawn too
            let drawing = match &self.drag {
                Some(Drag::Draw(s @ Shape::Censor { .. })) => Some(s),
                _ => None,
            };
            let veils: Vec<Shape> = self.shapes.iter().chain(drawing).filter(|s| matches!(s, Shape::Censor { .. })).cloned().collect();
            if !veils.is_empty() {
                self.video.veils(&painter.with_clip_rect(area.intersect(self.seen_rect)), &veils, &|p| self.to_screen(p));
            }
        }
        painter.with_clip_rect(area.intersect(self.seen_rect)).image(tex.id(), self.img_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);

        // zoom & pan with the wheel
        if cresp.hovered() {
            let (scroll, zoom_delta) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            if zoom_delta != 1.0 {
                self.zoom_by(zoom_delta);
            } else if scroll != Vec2::ZERO && (size.x > area.width() || size.y > area.height()) {
                self.pan += scroll;
            }
        }

        if video && self.video.locked() {
            // the recording is being written with what is drawn: nothing more is drawn now
            self.annotation_overlay(ui, area);
        } else if self.crop_mode.is_some() {
            self.crop_ui(ui, area, &cresp);
        } else if self.obj_crop.is_some() {
            self.obj_crop_ui(ui, area, &cresp);
        } else if self.cut.is_some() {
            self.cut_ui(ui, area, &cresp);
        } else if self.dropper {
            // the picture is not drawn on while a colour is taken from it
            self.dropper_ui(ui, &cresp);
            self.annotation_overlay(ui, area);
        } else {
            self.annotate_input(ui, &cresp);
            self.annotation_overlay(ui, area);
        }
        // the recording has its own row of buttons under its time line
        if !video {
            self.canvas_toolbars(ui, area);
        }
    }

    fn annotate_input(&mut self, ui: &mut Ui, resp: &egui::Response) {
        let ctx = ui.ctx().clone();
        let shift = ctx.input(|i| i.modifiers.shift);
        let ptr = resp.interact_pointer_pos().or(resp.hover_pos());
        let middle = ctx.input(|i| i.pointer.middle_down());
        if hovered_alone(&ctx, resp) {
            let mut c = match self.tool {
                Tool::Select => egui::CursorIcon::Default,
                Tool::Text => egui::CursorIcon::Text,
                // the pen and the healing brush show the brush itself in place of the pointer
                Tool::Pen | Tool::Heal => egui::CursorIcon::None,
                _ => egui::CursorIcon::Crosshair,
            };
            if let (Tool::Pen | Tool::Heal, Some(p)) = (self.tool, resp.hover_pos()) {
                let size = self.tool_size[self.tool as usize];
                let px = 1.0 / self.disp_scale;
                let width = if self.tool == Tool::Pen { stroke_width(size, px) } else { highlight_width(size, px) };
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("brush-cursor"))).with_clip_rect(resp.rect);
                brush_cursor(&painter, p, width * self.disp_scale / 2.0);
            }
            if matches!(self.tool, Tool::Select | Tool::Text) {
                // over a handle of the selected shape: say which way it pulls
                let framed = self.editing_text.or(self.selected.filter(|_| self.tool == Tool::Select));
                let (of, held) = match &self.drag {
                    Some(Drag::Handle { idx, which, .. }) => (Some(*idx), Some(*which)),
                    Some(Drag::Turn { idx, .. }) => (Some(*idx), Some(TURN)),
                    Some(Drag::Bend { idx, .. }) => (Some(*idx), Some(BEND)),
                    _ => (framed, None),
                };
                let over = held.or_else(|| framed.zip(ptr).and_then(|(i, p)| self.frame_handle_at(i, p).or_else(|| self.bend_handle_at(i, p).map(|_| BEND))));
                if let (Some(k), Some(s)) = (over, of.and_then(|i| self.shapes.get(i))) {
                    if k == TURN || k == BEND {
                        c = if held.is_some() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab };
                    } else if matches!(s, Shape::Image { .. } | Shape::Text { .. }) {
                        // the handles of a turned frame pull along its own sides
                        c = handle_cursor(k, s.angle());
                    }
                }
            }
            ctx.set_cursor_icon(c);
        }
        let px = 1.0 / self.disp_scale;
        // right-click on an annotation with the Select tool: select it and open its menu
        if resp.secondary_clicked() && self.tool == Tool::Select {
            if let Some(p) = ptr {
                self.finish_text();
                let bp = self.to_base(p);
                self.selected = self.hit_test(bp, 6.0 * px);
                if self.selected.is_some() {
                    self.pop = Some((Pop::Context, p + vec2(2.0, 2.0)));
                    self.pop_opened_frame = self.frame_no;
                } else if self.pop.map(|x| x.0) == Some(Pop::Context) {
                    self.pop = None;
                }
            }
            return;
        }
        let secondary = ctx.input(|i| i.pointer.secondary_down());
        let starting = (resp.drag_started() && !secondary) || (resp.clicked() && self.drag.is_none());
        if starting {
            let Some(p) = ptr else { return };
            // a drag is noticed only once the pointer has moved: it began where the button
            // went down, and that is the place that says what was caught
            let p = if resp.drag_started() { ctx.input(|i| i.pointer.press_origin()).unwrap_or(p) } else { p };
            let bp = self.to_base(p);
            self.stroke_done.clear();
            if middle {
                self.drag = Some(Drag::Pan);
            } else {
                let size = self.tool_size[self.tool as usize];
                let color = self.tool_color[self.tool as usize];
                match self.tool {
                    Tool::Select => {
                        // a text opened by a double click is written with this tool too, and
                        // its frame is pulled the same way
                        let caught = self.editing_text.filter(|_| resp.drag_started()).and_then(|i| Some((i, self.frame_handle_at(i, p)?)));
                        if let Some((idx, which)) = caught {
                            self.drag = self.grab(idx, which, true);
                            return;
                        }
                        self.finish_text();
                        // a double click on a point that bends the selected arrow takes it away
                        let bend = self.selected.zip(Some(p)).and_then(|(i, p)| Some((i, self.bend_handle_at(i, p).filter(|k| !k.1)?.0)));
                        if let (true, Some((i, k))) = (resp.double_clicked(), bend) {
                            self.push_undo();
                            if let Some(Shape::Arrow { bend, .. }) = self.shapes.get_mut(i) {
                                bend.remove(k);
                            }
                            self.drag = None;
                            self.dirty = true;
                            return;
                        }
                        let mut hit_handle = None;
                        // a double click opens what is under it, also at the very edge
                        if let Some(i) = self.selected.filter(|_| !resp.double_clicked()) {
                            hit_handle = self.frame_handle_at(i, p);
                        }
                        let bend_handle = self.selected.filter(|_| hit_handle.is_none() && !resp.double_clicked()).and_then(|i| Some((i, self.bend_handle_at(i, p)?)));
                        if let (Some(i), Some(k)) = (self.selected, hit_handle) {
                            self.drag = self.grab(i, k, false);
                        } else if let Some((idx, (at, insert))) = bend_handle {
                            self.drag = Some(Drag::Bend { idx, at, insert, pushed: false });
                        } else {
                            let before = self.selected;
                            let hit = self.hit_test(bp, 6.0 * px);
                            self.selected = hit;
                            if let Some(i) = hit {
                                if resp.double_clicked() && matches!(self.shapes[i], Shape::Text { .. }) {
                                    self.begin_text_edit(i);
                                } else if resp.double_clicked() && matches!(self.shapes[i], Shape::Image { .. }) {
                                    self.begin_obj_crop(i);
                                } else if resp.drag_started() && (before == Some(i) || !covers(&self.shapes[i], self.frame())) {
                                    // a picture that fills the sheet, the screenshot itself, moves
                                    // only once it is selected: a stray drag must not shift it
                                    self.drag = Some(Drag::Move { idx: i, last: bp, pushed: false });
                                }
                            }
                        }
                    }
                    Tool::Pen => self.drag = Some(Drag::Draw(Shape::Pen { pts: vec![bp], color, width: stroke_width(size, px) })),
                    Tool::Highlighter => self.drag = Some(Drag::Draw(Shape::Highlight { pts: vec![bp], color: hl_color(color), width: highlight_width(size, px) })),
                    Tool::Line => self.drag = Some(Drag::Draw(Shape::Line { a: bp, b: bp, color, width: stroke_width(size, px) })),
                    Tool::Arrow => self.drag = Some(Drag::Draw(Shape::Arrow { a: bp, b: bp, color, width: stroke_width(size, px), bend: Vec::new() })),
                    Tool::Rect => self.drag = Some(Drag::Draw(Shape::Rect { a: bp, b: bp, color, width: outline_width(size, px), fill: self.shape_fill, angle: 0.0 })),
                    Tool::Oval => self.drag = Some(Drag::Draw(Shape::Oval { a: bp, b: bp, color, width: outline_width(size, px), fill: self.shape_fill, angle: 0.0 })),
                    Tool::Censor => self.drag = Some(Drag::Draw(Shape::Censor { a: bp, b: bp, block: censor_block(size, px), angle: 0.0 })),
                    Tool::Heal => self.drag = Some(Drag::Draw(Shape::Heal { pts: vec![bp], width: highlight_width(size, px) })),
                    Tool::Text => {
                        let caught = self.editing_text.filter(|_| resp.drag_started()).and_then(|i| Some((i, self.frame_handle_at(i, p)?)));
                        if let Some((idx, which)) = caught {
                            // the text being written is already remembered for undo
                            self.drag = self.grab(idx, which, true);
                        } else if self.editing_text.is_some() {
                            self.finish_text();
                        } else if let Some(i) = self.hit_test(bp, 2.0 * px).filter(|i| matches!(self.shapes[*i], Shape::Text { .. })) {
                            self.begin_text_edit(i);
                        } else {
                            self.push_undo();
                            let sz = self.text_size * px;
                            self.shapes.push(Shape::Text {
                                pos: [bp[0], bp[1] - sz * 0.6],
                                text: String::new(),
                                color,
                                size: sz,
                                fill: self.text_fill,
                                outline: self.text_outline,
                                font: self.text_font,
                                area: [0.0, 0.0],
                                angle: 0.0,
                            });
                            let i = self.shapes.len() - 1;
                            self.editing_text = Some(i);
                            self.text_buf.clear();
                            self.dirty = true;
                        }
                    }
                    Tool::Number => {
                        self.push_undo();
                        self.shapes.push(Shape::Number {
                            pos: bp,
                            radius: marker_radius(size, px),
                            color,
                            fill: self.num_fill,
                            border: self.num_border,
                        });
                        self.dirty = true;
                    }
                }
            }
        }
        if resp.dragged() {
            let Some(p) = ptr else { return };
            let bp = self.to_base(p);
            let mut push = false;
            match &mut self.drag {
                Some(Drag::Draw(shape)) => match shape {
                    Shape::Pen { pts, .. } | Shape::Heal { pts, .. } => {
                        if pts.last().map(|l| (l[0] - bp[0]).hypot(l[1] - bp[1]) > 0.8 * px).unwrap_or(true) {
                            pts.push(bp);
                        }
                    }
                    Shape::Highlight { pts, .. } => {
                        let mut q = bp;
                        if shift {
                            q[1] = pts[0][1];
                        }
                        if pts.last().map(|l| (l[0] - q[0]).hypot(l[1] - q[1]) > 0.8 * px).unwrap_or(true) {
                            pts.push(q);
                        }
                    }
                    Shape::Line { a, b, .. } | Shape::Arrow { a, b, .. } => {
                        *b = bp;
                        if shift {
                            if (b[0] - a[0]).abs() > (b[1] - a[1]).abs() {
                                b[1] = a[1];
                            } else {
                                b[0] = a[0];
                            }
                        }
                    }
                    Shape::Rect { a, b, .. } | Shape::Oval { a, b, .. } | Shape::Censor { a, b, .. } => {
                        *b = bp;
                        if shift {
                            let d = (b[0] - a[0]).abs().max((b[1] - a[1]).abs());
                            b[0] = a[0] + d * (b[0] - a[0]).signum();
                            b[1] = a[1] + d * (b[1] - a[1]).signum();
                        }
                    }
                    _ => {}
                },
                Some(Drag::Move { idx, last, pushed }) => {
                    let d = [bp[0] - last[0], bp[1] - last[1]];
                    if d != [0.0, 0.0] {
                        if !*pushed {
                            *pushed = true;
                            push = true;
                        }
                        let i = *idx;
                        *last = bp;
                        if push {
                            // remember the state before the move for undo
                            if let Some(s) = self.base.map(|base| Snapshot { base, shapes: self.shapes.clone(), crop: self.crop, sheet: self.sheet }) {
                                self.undo.push(s);
                                self.redo.clear();
                            }
                        }
                        if let Some(s) = self.shapes.get_mut(i) {
                            s.translate(d);
                        }
                        self.dirty = true;
                    }
                }
                Some(Drag::Handle { idx, which, pushed }) => {
                    if !*pushed {
                        *pushed = true;
                        push = true;
                    }
                    let (i, w) = (*idx, *which);
                    if push {
                        if let Some(s) = self.base.map(|base| Snapshot { base, shapes: self.shapes.clone(), crop: self.crop, sheet: self.sheet }) {
                            self.undo.push(s);
                            self.redo.clear();
                        }
                    }
                    if let Some(s) = self.shapes.get_mut(i) {
                        if matches!(s, Shape::Text { .. }) {
                            // the width or the height of the box: the lines are broken to fit
                            resize_text(s, w, bp);
                        } else if matches!(s, Shape::Image { .. }) {
                            // a corner keeps the proportions unless Shift is held; a side
                            // changes the width or the height alone
                            resize_picture(s, w, bp, !shift, 8.0 * px);
                        } else {
                            resize_ends(s, w != 0, bp);
                        }
                    }
                    self.dirty = true;
                }
                Some(Drag::Bend { idx, at, insert, pushed }) => {
                    // a point is put in only now: put in where the faint handle is, it would
                    // already change the curve, and a plain click must change nothing
                    if !*pushed {
                        *pushed = true;
                        if let Some(s) = self.base.map(|base| Snapshot { base, shapes: self.shapes.clone(), crop: self.crop, sheet: self.sheet }) {
                            self.undo.push(s);
                            self.redo.clear();
                        }
                    }
                    if let Some(Shape::Arrow { bend, .. }) = self.shapes.get_mut(*idx) {
                        if *insert {
                            *insert = false;
                            bend.insert((*at).min(bend.len()), bp);
                        }
                        if let Some(q) = bend.get_mut(*at) {
                            *q = bp;
                        }
                    }
                    self.dirty = true;
                }
                Some(Drag::Turn { idx, orig, shown, pushed }) => {
                    // the round handle turns the shape; Shift keeps to steps of 15°
                    if let Some((turned, angle)) = turn_shape(orig, bp, shift) {
                        *shown = angle;
                        if !*pushed {
                            *pushed = true;
                            if let Some(s) = self.base.map(|base| Snapshot { base, shapes: self.shapes.clone(), crop: self.crop, sheet: self.sheet }) {
                                self.undo.push(s);
                                self.redo.clear();
                            }
                        }
                        if let Some(s) = self.shapes.get_mut(*idx) {
                            *s = turned;
                        }
                        self.dirty = true;
                    }
                }
                Some(Drag::Pan) => {
                    self.pan += resp.drag_delta();
                }
                None => {}
            }
        }
        let released = resp.drag_stopped() || resp.clicked();
        if released {
            let mut pieces = std::mem::take(&mut self.stroke_done);
            if !pieces.is_empty() && matches!(self.drag, Some(Drag::Draw(_))) {
                // a stroke drawn in pieces of different sizes: the last joins them if anything
                // was drawn with it, and all of them are one step back
                let Some(Drag::Draw(shape)) = self.drag.take() else { return };
                if matches!(&shape, Shape::Pen { pts, .. } | Shape::Heal { pts, .. } if pts.len() > 1) {
                    pieces.push(shape);
                }
                self.push_undo();
                if matches!(pieces[0], Shape::Pen { .. }) {
                    let b = pieces.iter().map(|s| s.bounds()).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]).unwrap();
                    let grown = grown_frame(self.frame(), b);
                    // the sheet over a recording is as large as its pictures and stays so
                    if grown != self.frame() && !self.video.open() {
                        self.dialog = Some(Dialog::GrowSheet(grown));
                    }
                }
                self.shapes.extend(pieces);
                self.dirty = true;
                return;
            }
            if let Some(Drag::Draw(shape)) = self.drag.take() {
                let b = shape.bounds();
                let big = (b[2] - b[0]) > 3.0 * px || (b[3] - b[1]) > 3.0 * px;
                let keep = match &shape {
                    Shape::Pen { .. } | Shape::Highlight { .. } | Shape::Heal { .. } => true,
                    Shape::Line { a, b, .. } | Shape::Arrow { a, b, .. } => (a[0] - b[0]).hypot(a[1] - b[1]) > 3.0 * px,
                    Shape::Rect { a, b, .. } | Shape::Oval { a, b, .. } | Shape::Censor { a, b, .. } => (a[0] - b[0]).abs() > 2.0 * px && (a[1] - b[1]).abs() > 2.0 * px,
                    _ => big,
                };
                if keep {
                    self.push_undo();
                    // the strength of a censor block can still be set once it is seen
                    self.fresh_censor = matches!(shape, Shape::Censor { .. }).then_some(self.shapes.len());
                    // a stroke or a figure that goes past the sheet: the user is asked whether
                    // the sheet should grow to show it whole
                    if matches!(shape, Shape::Pen { .. } | Shape::Line { .. } | Shape::Arrow { .. } | Shape::Rect { .. } | Shape::Oval { .. }) {
                        let grown = grown_frame(self.frame(), shape.bounds());
                        if grown != self.frame() && !self.video.open() {
                            self.dialog = Some(Dialog::GrowSheet(grown));
                        }
                    }
                    self.shapes.push(shape);
                    self.dirty = true;
                }
            } else {
                self.drag = None;
            }
        }
    }

    /// The size of the tool changed with a stroke of the pen or the healing brush being drawn:
    /// what is drawn so far is kept as it is, and the stroke goes on from its last point with
    /// the new size, as in Photoshop.
    fn restroke(&mut self) {
        let px = 1.0 / self.disp_scale;
        let size = self.tool_size[self.tool as usize];
        let Some(Drag::Draw(shape)) = &mut self.drag else { return };
        let (pts, width, new) = match shape {
            Shape::Pen { pts, width, .. } => (pts, width, stroke_width(size, px)),
            Shape::Heal { pts, width } => (pts, width, highlight_width(size, px)),
            _ => return,
        };
        if pts.len() < 2 {
            // nothing drawn yet: the stroke simply starts with the new size
            *width = new;
            return;
        }
        let last = *pts.last().unwrap();
        let mut next = shape.clone();
        if let Shape::Pen { pts, width, .. } | Shape::Heal { pts, width } = &mut next {
            *pts = vec![last];
            *width = new;
        }
        let done = std::mem::replace(shape, next);
        self.stroke_done.push(done);
    }

    fn begin_text_edit(&mut self, i: usize) {
        if let Some(Shape::Text { text, .. }) = self.shapes.get(i) {
            let t = text.clone();
            self.push_undo();
            self.text_buf = t;
            self.editing_text = Some(i);
            self.selected = None;
        }
    }

    fn hit_test(&self, p: P, tol: f32) -> Option<usize> {
        (0..self.shapes.len()).rev().find(|i| self.shapes[*i].hit(p, tol))
    }

    fn annotation_overlay(&mut self, ui: &mut Ui, area: Rect) {
        let painter = ui.painter().with_clip_rect(area);
        let mut heal_tex = None;
        if let Some(Drag::Draw(shape)) = &self.drag {
            let sc = self.disp_scale;
            match shape {
                Shape::Pen { .. } | Shape::Highlight { .. } => {
                    // drawn the way it will be when let go, smoothed and with round joins: the
                    // pieces of other sizes the stroke has so far, then the one being drawn
                    let pieces: Vec<StrokePiece> = self
                        .stroke_done
                        .iter()
                        .chain([shape])
                        .filter_map(|s| match s {
                            Shape::Pen { pts, color, width } => Some((pts.iter().map(|p| self.to_screen(*p)).collect(), width * sc, *color, false)),
                            Shape::Highlight { pts, color, width } => Some((pts.iter().map(|p| self.to_screen(*p)).collect(), width * sc, *color, true)),
                            _ => None,
                        })
                        .collect();
                    if let Some((img, r)) = stroke_preview(&pieces, ui.ctx().pixels_per_point()) {
                        let tex = ui.ctx().load_texture("stroke-preview", img, egui::TextureOptions::LINEAR);
                        painter.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                        heal_tex = Some(tex);
                    }
                }
                Shape::Heal { .. } => {
                    // where it will heal, as a round brush, until it is let go: every piece of
                    // the stroke, each as wide as it was drawn
                    let lines: Vec<(Vec<Pos2>, f32)> = self
                        .stroke_done
                        .iter()
                        .chain([shape])
                        .filter_map(|s| match s {
                            Shape::Heal { pts, width } => Some((pts.iter().map(|p| self.to_screen(*p)).collect(), width * sc)),
                            _ => None,
                        })
                        .collect();
                    if let Some((img, r)) = heal_preview(&lines, ui.ctx().pixels_per_point()) {
                        let tex = ui.ctx().load_texture("heal-preview", img, egui::TextureOptions::LINEAR);
                        painter.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                        heal_tex = Some(tex);
                    }
                }
                Shape::Line { a, b, color, width } => {
                    painter.line_segment([self.to_screen(*a), self.to_screen(*b)], Stroke::new(width * sc, *color));
                }
                // an arrow being drawn is always straight
                Shape::Arrow { a, b, color, width, .. } => {
                    let (sa, sb) = (self.to_screen(*a), self.to_screen(*b));
                    let st = Stroke::new(width * sc, *color);
                    painter.line_segment([sa, sb], st);
                    let d = sb - sa;
                    let len = d.length().max(0.001);
                    let head = (width * sc * 4.5).min(len * 0.45);
                    let ang = d.y.atan2(d.x);
                    for s in [-1.0f32, 1.0] {
                        let ha = ang + std::f32::consts::PI - s * 0.52;
                        painter.line_segment([sb, sb + vec2(ha.cos(), ha.sin()) * head], st);
                    }
                }
                Shape::Rect { a, b, color, width, fill, .. } => {
                    let r = Rect::from_two_pos(self.to_screen(*a), self.to_screen(*b));
                    painter.rect_filled(r, CornerRadius::ZERO, *fill);
                    painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(width * sc, *color), StrokeKind::Middle);
                }
                Shape::Oval { a, b, color, width, fill, .. } => {
                    let r = Rect::from_two_pos(self.to_screen(*a), self.to_screen(*b));
                    let n = 64;
                    let pts: Vec<Pos2> = (0..n)
                        .map(|i| {
                            let t = i as f32 / n as f32 * std::f32::consts::TAU;
                            r.center() + vec2(t.cos() * r.width() / 2.0, t.sin() * r.height() / 2.0)
                        })
                        .collect();
                    painter.add(egui::Shape::convex_polygon(pts.clone(), *fill, Stroke::NONE));
                    painter.add(egui::Shape::closed_line(pts, Stroke::new(width * sc, *color)));
                }
                Shape::Censor { a, b, .. } => {
                    // the squares come as it is drawn, each of the colour of what is under it
                    // (over a recording they are painted under the sheet, from its picture)
                    if !self.video.open() {
                        self.paint_veil(&painter, shape, ui.ctx().pixels_per_point());
                    }
                    let r = Rect::from_two_pos(self.to_screen(*a), self.to_screen(*b));
                    painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);
                }
                _ => {}
            }
        }
        self.heal_preview = heal_tex;
        if let Some(i) = self.selected {
            // the frame turns with the shape, and so do the handles on it
            self.paint_frame(&painter, i, 1.5, 8.0);
        }
        if let Some(i) = self.editing_text {
            // the box can be made wider or higher, and turned, while the text is being written
            self.paint_frame(&painter, i, 1.0, 7.0);
        }
    }

    /// The crop view: more of the sheet than the frame holds, dimmed outside the frame. The
    /// frame is moved by its corners, by any of its sides or as a whole, and may be pulled past
    /// the picture, which makes the sheet larger.
    fn crop_ui(&mut self, ui: &mut Ui, area: Rect, resp: &egui::Response) {
        let ctx = ui.ctx().clone();
        let Some([bw, bh]) = self.base else { return };
        let (origin, scale, off) = (self.img_rect.min, self.disp_scale, self.layout.off);
        let to_s = move |p: P| origin + vec2(p[0] + off[0], p[1] + off[1]) * scale;
        let to_b = move |p: Pos2| {
            let o = (p - origin) / scale;
            [o.x - off[0], o.y - off[1]]
        };
        let on_screen = move |r: [f32; 4]| Rect::from_two_pos(to_s([r[0], r[1]]), to_s([r[2], r[3]]));
        // four pixels of the screen, in the sheet's pixels
        let min = 4.0 / scale;
        // where the button went down: by the time a drag is noticed the pointer has moved on
        let pressed = ctx.input(|i| i.pointer.press_origin());
        let ptr = resp.interact_pointer_pos();
        let keys = crop_keys(&ctx);
        let Some(cm) = self.crop_mode.as_mut() else { return };
        let world = cm.world;
        let within = [world[0] as f32, world[1] as f32, (world[0] + world[2]) as f32, (world[1] + world[3]) as f32];
        let mut let_go = false;
        if resp.drag_started_by(egui::PointerButton::Primary) {
            if let Some(p) = pressed.or(ptr) {
                let r = on_screen(cm.rect);
                // a corner or a side, the frame itself, or, outside it, a new frame drawn from here
                let which = catch_frame(r, p).unwrap_or(if r.contains(p) { 8 } else { 9 });
                cm.drag = Some((which, to_b(p), cm.rect));
            }
        }
        if resp.dragged() {
            if let (Some(p), Some((which, start, orig))) = (ptr, cm.drag) {
                let now = to_b(p);
                // with a key held the frame keeps to the sheet unless the hand leaves it
                let room = |frame: [f32; 4]| if keys == CropKeys::default() { within } else { crop_room(within, [0.0, 0.0, bw as f32, bh as f32], frame, now) };
                cm.rect = if which == 9 {
                    draw_crop(start, now, room([start[0], start[1], start[0], start[1]]), keys, 1.0)
                } else {
                    pull_crop(orig, which, [now[0] - start[0], now[1] - start[1]], room(orig), min, keys, 1.0)
                };
            }
        }
        if resp.drag_stopped() {
            if let Some((_, _, orig)) = cm.drag.take() {
                // a frame too small to mean anything: the one before it stays
                if cm.rect[2] - cm.rect[0] < min || cm.rect[3] - cm.rect[1] < min {
                    cm.rect = orig;
                }
                let_go = true;
            }
        }
        let (rect, held) = (cm.rect, cm.drag.map(|d| d.0));
        if let_go {
            // a frame pulled to the edge of what is shown gets more room to be pulled further
            let grown = self.crop_world(rect, Some(world));
            if grown != world {
                if let Some(cm) = self.crop_mode.as_mut() {
                    cm.world = grown;
                }
                self.dirty = true;
            }
        }
        let r = on_screen(rect);
        let over = resp.hover_pos().filter(|_| hovered_alone(&ctx, resp));
        if let Some(k) = held.or_else(|| over.map(|p| catch_frame(r, p).unwrap_or(if r.contains(p) { 8 } else { 9 }))) {
            ctx.set_cursor_icon(frame_cursor(k));
        }
        let painter = ui.painter().with_clip_rect(area);
        let shade = Color32::from_black_alpha(150);
        let ir = self.img_rect;
        painter.rect_filled(Rect::from_min_max(ir.min, pos2(ir.right(), r.top())), CornerRadius::ZERO, shade);
        painter.rect_filled(Rect::from_min_max(pos2(ir.left(), r.bottom()), ir.max), CornerRadius::ZERO, shade);
        painter.rect_filled(Rect::from_min_max(pos2(ir.left(), r.top()), pos2(r.left(), r.bottom())), CornerRadius::ZERO, shade);
        painter.rect_filled(Rect::from_min_max(pos2(r.right(), r.top()), pos2(ir.right(), r.bottom())), CornerRadius::ZERO, shade);
        // where the sheet ended when it was opened
        painter.rect_stroke(on_screen([0.0, 0.0, bw as f32, bh as f32]), CornerRadius::ZERO, Stroke::new(1.0, Color32::from_white_alpha(50)), StrokeKind::Middle);
        painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);
        for k in 1..3 {
            let x = r.left() + r.width() * k as f32 / 3.0;
            let y = r.top() + r.height() * k as f32 / 3.0;
            painter.vline(x, r.y_range(), Stroke::new(1.0, Color32::from_white_alpha(70)));
            painter.hline(r.x_range(), y, Stroke::new(1.0, Color32::from_white_alpha(70)));
        }
        for (k, h) in handle_points(rect).iter().enumerate() {
            let (c, size) = (to_s(*h), if k < 4 { 7.0 } else { 5.0 });
            painter.circle_filled(c, size + 1.0, Color32::from_black_alpha(90));
            painter.circle_filled(c, size, Color32::WHITE);
        }
        let label = format!("{} × {}", (rect[2].round() - rect[0].round()).max(1.0), (rect[3].round() - rect[1].round()).max(1.0));
        painter.text(r.center_top() + vec2(0.0, -14.0), Align2::CENTER_CENTER, label, semibold(13.0), TEXT);

        // the buttons
        let cy = area.bottom() - 35.0;
        let cx = area.center().x - 25.0;
        let confirm = Rect::from_center_size(pos2(cx, cy), vec2(120.0, 40.0));
        if pill_button(ui, confirm, Id::new("crop-ok"), tr("Confirm"), Some(ic::CHECK), ACCENT, ACCENT_HOVER, 20.0).clicked() {
            self.apply_crop();
            return;
        }
        let reset = Rect::from_center_size(pos2(cx + 110.0, cy), vec2(40.0, 40.0));
        if pill_button(ui, reset, Id::new("crop-reset"), "", Some(ic::ARROW_COUNTER_CLOCKWISE), PILL, BTN, 20.0).on_hover_text(tr("The sheet as it was opened")).clicked() {
            if let Some(cm) = self.crop_mode.as_mut() {
                cm.rect = [0.0, 0.0, bw as f32, bh as f32];
            }
        }
        let trim = Rect::from_center_size(pos2(cx + 160.0, cy), vec2(40.0, 40.0));
        // (the sheet over a recording is clear: there is nothing on it to pull the frame in to)
        if !self.video.open() && pill_button(ui, trim, Id::new("crop-trim"), "", Some(ic::CORNERS_IN), PILL, BTN, 20.0).on_hover_text(tr("Trim: the frame around what lies on the sheet")).clicked() {
            self.trim_crop();
        }
        let back = Rect::from_center_size(pos2(cx - 110.0, cy), vec2(40.0, 40.0));
        if pill_button(ui, back, Id::new("crop-back"), "", Some(ic::X), PILL, BTN, 20.0).on_hover_text(tr("Leave crop (Esc)")).clicked() {
            self.toggle_crop();
            return;
        }
    }

    // ------------------------------------------------------------ cutting a band out

    fn toggle_cut(&mut self) {
        if self.base.is_none() || self.cut.take().is_some() {
            return;
        }
        self.finish_text();
        self.leave_obj_crop();
        if self.crop_mode.take().is_some() {
            self.dirty = true;
        }
        self.drag = None;
        self.selected = None;
        self.pop = None;
        self.cut = Some(CutState::default());
    }

    /// Takes the band marked from `from` to `to` out of the sheet and joins what is left.
    fn apply_cut(&mut self, rows: bool, from: f32, to: f32) {
        let Some(base) = self.base else { return };
        // a drag of a pixel or two on the screen is a slip of the hand
        if (from - to).abs() * self.disp_scale < 3.0 {
            return;
        }
        let frame = self.frame();
        let cut = Cut { rows, from, to, edge: self.cut_edge };
        let Some((shapes, new)) = cut_out(&self.shapes, frame, &cut) else {
            self.show_toast(tr("Nothing would be left of the picture"));
            return;
        };
        self.finish_text();
        self.push_undo();
        // the sheet as it was opened gets shorter by as much as the frame did
        let ax = if cut.rows { 1 } else { 0 };
        let mut base = base;
        base[ax] = base[ax].saturating_sub((frame[ax + 2] - new[ax + 2]).max(0) as u32).max(1);
        self.shapes = shapes;
        self.fresh_censor = None;
        self.selected = None;
        self.base = Some(base);
        self.crop = (new != [0, 0, base[0] as i32, base[1] as i32]).then_some(new);
        self.dirty = true;
    }

    /// The Cut Out tool: a drag marks a band across the sheet, or down it, between two lines;
    /// letting go takes the band out. Shift held turns the band the other way, also in the
    /// middle of a drag.
    fn cut_ui(&mut self, ui: &mut Ui, area: Rect, resp: &egui::Response) {
        let ctx = ui.ctx().clone();
        let f = self.frame();
        let (origin, scale, off) = (self.img_rect.min, self.disp_scale, self.layout.off);
        let to_s = move |p: P| origin + vec2(p[0] + off[0], p[1] + off[1]) * scale;
        let to_b = move |p: Pos2| {
            let o = (p - origin) / scale;
            [o.x - off[0], o.y - off[1]]
        };
        let turned = ctx.input(|i| i.modifiers.shift);
        let rows = self.cut_rows != turned;
        let ax = if rows { 1 } else { 0 };
        let (first, last) = (f[ax] as f32, (f[ax] + f[ax + 2]) as f32);
        let along = move |p: P| p[ax].clamp(first, last);
        let sheet = Rect::from_two_pos(to_s([f[0] as f32, f[1] as f32]), to_s([(f[0] + f[2]) as f32, (f[1] + f[3]) as f32]));
        let pressed = ctx.input(|i| i.pointer.press_origin());
        let ptr = resp.interact_pointer_pos();
        let mut marked = None;
        if let Some(cut) = self.cut.as_mut() {
            if resp.drag_started_by(egui::PointerButton::Primary) {
                if let Some(p) = pressed.or(ptr) {
                    cut.drag = Some((to_b(p), to_b(p)));
                }
            }
            if resp.dragged() {
                if let (Some(p), Some(d)) = (ptr, cut.drag.as_mut()) {
                    d.1 = to_b(p);
                }
            }
            if resp.drag_stopped() {
                marked = cut.drag.take();
            }
        }
        if let Some((from, to)) = marked {
            self.apply_cut(rows, along(from), along(to));
        }
        if hovered_alone(&ctx, resp) {
            ctx.set_cursor_icon(if rows { egui::CursorIcon::ResizeVertical } else { egui::CursorIcon::ResizeHorizontal });
        }
        let painter = ui.painter().with_clip_rect(area);
        // a line across the sheet (or down it) at `v`
        let line = |v: f32| {
            let at = to_s(if rows { [f[0] as f32, v] } else { [v, f[1] as f32] });
            for stroke in [Stroke::new(3.0, Color32::from_black_alpha(110)), Stroke::new(1.0, Color32::WHITE)] {
                if rows {
                    painter.hline(sheet.x_range(), at.y, stroke);
                } else {
                    painter.vline(at.x, sheet.y_range(), stroke);
                }
            }
        };
        match self.cut.as_ref().and_then(|c| c.drag) {
            Some((a, b)) => {
                let (a, b) = (along(a), along(b));
                let (a, b) = (a.min(b), a.max(b));
                let band = if rows {
                    Rect::from_min_max(pos2(sheet.left(), to_s([0.0, a]).y), pos2(sheet.right(), to_s([0.0, b]).y))
                } else {
                    Rect::from_min_max(pos2(to_s([a, 0.0]).x, sheet.top()), pos2(to_s([b, 0.0]).x, sheet.bottom()))
                };
                painter.rect_filled(band, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0xe0, 0x1b, 0x24, 90));
                line(a);
                line(b);
                let n = (b.round() - a.round()).max(0.0);
                let text = format!("− {n} px");
                let galley = painter.layout_no_wrap(text, semibold(13.0), TEXT);
                let tag = Rect::from_center_size(band.center(), galley.size() + vec2(16.0, 8.0));
                painter.rect_filled(tag, CornerRadius::same(8), Color32::from_black_alpha(190));
                painter.galley(tag.center() - galley.size() / 2.0, galley, TEXT);
            }
            None => {
                if let Some(p) = resp.hover_pos().filter(|p| sheet.expand(2.0).contains(*p)) {
                    line(along(to_b(p)));
                }
            }
        }
        // leave, then the direction of the band and the look of its edges
        let cy = area.bottom() - 35.0;
        let left = area.center().x - 193.0;
        let back = Rect::from_center_size(pos2(left + 20.0, cy), vec2(40.0, 40.0));
        if pill_button(ui, back, Id::new("cut-back"), "", Some(ic::X), PILL, BTN, 20.0).on_hover_text(tr("Leave Cut Out (Esc)")).clicked() {
            self.cut = None;
            return;
        }
        let gl = left + 52.0;
        let group = Rect::from_min_max(pos2(gl, cy - 23.0), pos2(gl + 334.0, cy + 23.0));
        ui.painter().rect_filled(group, CornerRadius::same(12), PILL);
        ui.painter().rect_stroke(group, CornerRadius::same(12), Stroke::new(1.0, Color32::from_rgb(0x30, 0x30, 0x34)), StrokeKind::Inside);
        let _ = ui.interact(group, Id::new("cut-group"), Sense::click());
        ui.painter().vline(gl + 91.0, (cy - 12.0)..=(cy + 12.0), Stroke::new(1.0, SEP));
        let button = |ui: &mut Ui, x: f32, id: &str, glyph: &str, on: bool, tip: &str| {
            let r = Rect::from_center_size(pos2(x, cy), vec2(34.0, 34.0));
            round_icon_button(ui, r, Id::new(id), glyph, 18.0, on, None, true).on_hover_text(tip).clicked()
        };
        if button(ui, gl + 27.0, "cut-rows", ic::ROWS, rows, tr("A band across the picture")) {
            self.cut_rows = !turned;
        }
        if button(ui, gl + 65.0, "cut-columns", ic::COLUMNS, !rows, tr("A band down the picture")) {
            self.cut_rows = turned;
        }
        // each look is drawn as the two edges it leaves
        for (i, edge) in CutEdge::ALL.into_iter().enumerate() {
            let x = gl + 117.0 + 38.0 * i as f32;
            if button(ui, x, cut_edge_name(edge).0, "", self.cut_edge == edge, cut_edge_name(edge).1) {
                self.cut_edge = edge;
            }
            paint_cut_edge(ui.painter(), pos2(x, cy), edge);
        }
    }

    /// The crop view of one picture object: the whole picture dimmed, the kept part bright
    /// inside a frame with eight handles.
    fn obj_crop_ui(&mut self, ui: &mut Ui, area: Rect, resp: &egui::Response) {
        let ctx = ui.ctx().clone();
        let Some(idx) = self.obj_crop.as_ref().map(|c| c.idx) else { return };
        let Some(Shape::Image { a, b, pic, src, .. }) = self.shapes.get(idx).cloned() else {
            self.leave_obj_crop();
            return;
        };
        let (pw, ph) = (pic.width() as f32, pic.height() as f32);
        let kx = (b[0] - a[0]) / (src[2] - src[0]).max(0.001);
        let ky = (b[1] - a[1]) / (src[3] - src[1]).max(0.001);
        // where the picture's own top left corner is, in the screenshot's pixels
        let (ox, oy) = (a[0] - src[0] * kx, a[1] - src[1] * ky);
        let (origin, scale, off) = (self.img_rect.min, self.disp_scale, self.layout.off);
        // a pixel of the picture on the screen, and back
        let to_s = |p: P| origin + vec2(ox + p[0] * kx + off[0], oy + p[1] * ky + off[1]) * scale;
        let to_pic = |p: Pos2| {
            let o = (p - origin) / scale;
            [(o.x - off[0] - ox) / kx, (o.y - off[1] - oy) / ky]
        };
        // eight screen pixels, in the picture's pixels
        let min = (8.0 / (kx.min(ky) * scale).max(0.0001)).max(1.0).min(pw.min(ph));
        let ptr = resp.interact_pointer_pos();
        let pressed = ctx.input(|i| i.pointer.press_origin());
        let keys = crop_keys(&ctx);
        let Some(oc) = self.obj_crop.as_mut() else { return };
        if oc.tex.is_none() {
            let max_side = ctx.input(|i| i.max_texture_side).max(256) as u32;
            let (pm, _) = pic.within(max_side);
            let ci = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
            oc.tex = Some(ctx.load_texture("object-crop", ci, egui::TextureOptions::LINEAR));
        }
        if resp.drag_started_by(egui::PointerButton::Primary) {
            // where the button went down, not where the pointer is once the drag is noticed
            if let Some(p) = pressed.or(ptr) {
                let frame = Rect::from_two_pos(to_s([oc.rect[0], oc.rect[1]]), to_s([oc.rect[2], oc.rect[3]]));
                // a handle or a side, the frame itself, or, outside it, a new frame drawn from here
                let which = catch_frame(frame, p).unwrap_or(if frame.contains(p) { 8 } else { 9 });
                oc.drag = Some((which, to_pic(p), oc.rect));
            }
        }
        if resp.dragged() {
            if let (Some(p), Some((which, start, orig))) = (ptr, oc.drag) {
                let now = to_pic(p);
                // a picture shown stretched: a square on the screen is not one in its pixels
                let (within, shape) = ([0.0, 0.0, pw, ph], ky / kx);
                oc.rect = if which == 9 { draw_crop(start, now, within, keys, shape) } else { pull_crop(orig, which, [now[0] - start[0], now[1] - start[1]], within, min, keys, shape) };
            }
        }
        if resp.drag_stopped() {
            if let Some((_, _, orig)) = oc.drag.take() {
                // a frame too small to mean anything: the one before it stays
                if oc.rect[2] - oc.rect[0] < min || oc.rect[3] - oc.rect[1] < min {
                    oc.rect = orig;
                }
            }
        }
        let rect = oc.rect;
        let tex = oc.tex.clone();
        let held = oc.drag.map(|d| d.0);
        let painter = ui.painter().with_clip_rect(area);
        painter.rect_filled(self.img_rect, CornerRadius::ZERO, Color32::from_black_alpha(120));
        let whole = Rect::from_two_pos(to_s([0.0, 0.0]), to_s([pw, ph]));
        let r = Rect::from_two_pos(to_s([rect[0], rect[1]]), to_s([rect[2], rect[3]]));
        let over = resp.hover_pos().filter(|_| hovered_alone(&ctx, resp));
        if let Some(k) = held.or_else(|| over.map(|p| catch_frame(r, p).unwrap_or(if r.contains(p) { 8 } else { 9 }))) {
            ctx.set_cursor_icon(frame_cursor(k));
        }
        if let Some(tex) = &tex {
            painter.image(tex.id(), whole, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::from_gray(70));
            let uv = Rect::from_min_max(pos2(rect[0] / pw, rect[1] / ph), pos2(rect[2] / pw, rect[3] / ph));
            painter.image(tex.id(), r, uv, Color32::WHITE);
        }
        painter.rect_stroke(whole, CornerRadius::ZERO, Stroke::new(1.0, Color32::from_white_alpha(60)), StrokeKind::Middle);
        painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);
        for k in 1..3 {
            let x = r.left() + r.width() * k as f32 / 3.0;
            let y = r.top() + r.height() * k as f32 / 3.0;
            painter.vline(x, r.y_range(), Stroke::new(1.0, Color32::from_white_alpha(70)));
            painter.hline(r.x_range(), y, Stroke::new(1.0, Color32::from_white_alpha(70)));
        }
        for (k, h) in handle_points(rect).iter().enumerate() {
            painter.circle_filled(to_s(*h), if k < 4 { 7.0 } else { 5.0 }, Color32::WHITE);
        }
        let label = format!("{} × {}", (rect[2] - rect[0]).round(), (rect[3] - rect[1]).round());
        painter.text(r.center_top() + vec2(0.0, -14.0), Align2::CENTER_CENTER, label, semibold(13.0), TEXT);
        let cy = area.bottom() - 35.0;
        let confirm = Rect::from_center_size(pos2(area.center().x, cy), vec2(120.0, 40.0));
        if pill_button(ui, confirm, Id::new("objcrop-ok"), tr("Confirm"), Some(ic::CHECK), ACCENT, ACCENT_HOVER, 20.0).clicked() {
            self.apply_obj_crop();
        }
        let reset = Rect::from_center_size(pos2(area.center().x + 110.0, cy), vec2(40.0, 40.0));
        if pill_button(ui, reset, Id::new("objcrop-reset"), "", Some(ic::ARROW_COUNTER_CLOCKWISE), PILL, BTN, 20.0).on_hover_text(tr("The whole picture")).clicked() {
            if let Some(oc) = self.obj_crop.as_mut() {
                oc.rect = [0.0, 0.0, pw, ph];
            }
        }
        let back = Rect::from_center_size(pos2(area.center().x - 110.0, cy), vec2(40.0, 40.0));
        if pill_button(ui, back, Id::new("objcrop-back"), "", Some(ic::X), PILL, BTN, 20.0).on_hover_text(tr("Leave crop (Esc)")).clicked() {
            self.leave_obj_crop();
        }
    }

    fn canvas_toolbars(&mut self, ui: &mut Ui, area: Rect) {
        if self.crop_mode.is_some() || self.obj_crop.is_some() || self.cut.is_some() {
            return;
        }
        let y = area.bottom() - 12.0 - 23.0;
        let group = |ui: &mut Ui, left: f32, n: usize| {
            let r = Rect::from_min_size(pos2(left, y - 23.0), vec2(14.0 + 34.0 * n as f32, 46.0));
            ui.painter().rect_filled(r, CornerRadius::same(12), PILL);
            ui.painter().rect_stroke(r, CornerRadius::same(12), Stroke::new(1.0, Color32::from_rgb(0x30, 0x30, 0x34)), StrokeKind::Inside);
            let _ = ui.interact(r, Id::new(("tbgroup", left as i32)), Sense::click());
            r
        };
        let btn = |ui: &mut Ui, c: Pos2, id: &str, g: &str, enabled: bool, tip: &str| -> bool {
            let r = Rect::from_center_size(c, vec2(32.0, 32.0));
            round_icon_button(ui, r, Id::new(id), g, 18.0, false, None, enabled).on_hover_text(tip).clicked()
        };
        let picture = self.selected.filter(|i| matches!(self.shapes.get(*i), Some(Shape::Image { .. })));
        let n_left = if picture.is_some() {
            4
        } else if self.selected.is_some() {
            3
        } else {
            2
        };
        let gl = group(ui, area.left() + 13.0, n_left);
        if btn(ui, pos2(gl.left() + 24.0, y), "t-crop", ic::CROP, true, tr("Crop (Ctrl+R)")) {
            self.toggle_crop();
        }
        if btn(ui, pos2(gl.left() + 58.0, y), "t-ocr", ic::SCAN, true, tr("Extract text")) {
            let ctx = ui.ctx().clone();
            self.extract_text(&ctx);
        }
        if n_left >= 3 && btn(ui, pos2(gl.left() + 92.0, y), "t-erase", ic::ERASER, true, tr("Erase selected (Delete)")) {
            self.delete_selected();
        }
        if let Some(i) = picture {
            if btn(ui, pos2(gl.left() + 126.0, y), "t-objcrop", ic::FRAME_CORNERS, true, tr("Crop this picture (double-click)")) {
                self.begin_obj_crop(i);
            }
        }
        let gh = group(ui, area.right() - 12.0 - 116.0, 3);
        let can_undo = !self.undo.is_empty();
        let can_redo = !self.redo.is_empty();
        if btn(ui, pos2(gh.left() + 24.0, y), "t-undo", ic::ARROW_U_UP_LEFT, can_undo, tr("Undo (Ctrl+Z)")) {
            self.do_undo();
        }
        if btn(ui, pos2(gh.left() + 58.0, y), "t-redo", ic::ARROW_U_UP_RIGHT, can_redo, tr("Redo (Ctrl+Shift+Z)")) {
            self.do_redo();
        }
        if btn(ui, pos2(gh.left() + 92.0, y), "t-clear", ic::TRASH, true, tr("Clear all annotations")) {
            self.clear_all();
        }
        let gz = group(ui, gh.left() - 13.0 - 82.0, 2);
        if btn(ui, pos2(gz.left() + 24.0, y), "t-zout", ic::MAGNIFYING_GLASS_MINUS, true, tr("Zoom out (Ctrl+−)")) {
            self.zoom_by(0.8);
        }
        if btn(ui, pos2(gz.left() + 58.0, y), "t-zin", ic::MAGNIFYING_GLASS_PLUS, true, tr("Zoom in (Ctrl++)")) {
            self.zoom_by(1.2);
        }
        // the scale against the picture's real size; hidden while the picture is at 100%
        let ppp = ui.ctx().pixels_per_point();
        let percent = (self.disp_scale * ppp * 100.0).round();
        let zoomed = (self.zoom - 1.0).abs() > 0.01;
        if zoomed || percent != 100.0 {
            let zr = Rect::from_center_size(pos2(gz.left() - 40.0, y), vec2(62.0, 34.0));
            let resp = ui.interact(zr, Id::new("zoom-reset"), Sense::click());
            ui.painter().rect_filled(zr, CornerRadius::same(10), PILL);
            ui.painter().text(zr.center(), Align2::CENTER_CENTER, format!("{percent:.0}%"), semibold(13.0), TEXT);
            if zoomed {
                if resp.on_hover_text(tr("Reset zoom (Ctrl+0)")).clicked() {
                    self.zoom = 1.0;
                    self.pan = Vec2::ZERO;
                }
            } else if resp.on_hover_text(tr("Made smaller to fit the window. Click for the real size")).clicked() {
                // it was shrunk to fit: this many times larger is its real size
                self.zoom = (1.0 / (self.disp_scale * ppp)).min(self.zoom_max);
            }
        }
    }

    /// White, see-through or another colour for the sheet under the picture, seen where it is
    /// larger than the picture or the picture is clear: three dots ending at `right`.
    fn sheet_buttons(&mut self, ui: &mut Ui, right: f32, cy: f32) {
        let dot = |k: f32| pos2(right - 11.0 - (2.0 - k) * 34.0, cy);
        let sheet = self.sheet;
        let mut set = |app: &mut Self, c: Color32| {
            if app.sheet != c {
                app.push_undo();
                app.sheet = c;
                app.dirty = true;
            }
        };
        if color_dot(ui, dot(0.0), 11.0, Id::new("sheet-white"), Color32::WHITE, sheet == Color32::WHITE, true).on_hover_text(tr("White where the sheet is larger than the picture")).clicked() {
            set(self, Color32::WHITE);
        }
        if color_dot(ui, dot(1.0), 11.0, Id::new("sheet-clear"), Color32::TRANSPARENT, sheet.a() == 0, true).on_hover_text(tr("Nothing there: see-through")).clicked() {
            set(self, Color32::TRANSPARENT);
        }
        let own = sheet != Color32::WHITE && sheet.a() > 0;
        let more = if own { color_dot(ui, dot(2.0), 11.0, Id::new("sheet-own"), sheet, true, true) } else { rainbow_dot(ui, dot(2.0), 11.0, Id::new("sheet-own")) };
        if more.on_hover_text(tr("Another colour")).clicked() {
            self.toggle_pop(Pop::Custom(ColorTarget::Sheet), dot(2.0) + vec2(-130.0, -330.0));
        }
    }

    // ------------------------------------------------------------ popovers

    fn popovers(&mut self, ui: &mut Ui) {
        self.pop_rect = None;
        // the eyedropper belongs to an open colour picker and goes with it
        if !matches!(self.pop, Some((Pop::Custom(_), _))) {
            self.dropper = false;
            self.dropped = None;
        }
        // a click on the picture that takes a colour does not close the picker
        let dropping = self.dropper || self.dropped.is_some();
        let Some((pop, at)) = self.pop else { return };
        // with Select the options are there for the selected object only: they go when it is
        // no longer selected, as after a step back
        let of_object = matches!(pop, Pop::Custom(ColorTarget::Tool) | Pop::FillPick(_) | Pop::TextFont);
        if of_object && self.tool == Tool::Select && self.option_target().is_none() {
            self.pop = None;
            return;
        }
        let ctx = ui.ctx().clone();
        let mut close = false;
        // what the selected object or the text being written has, for the options that set it
        let own = self.option_target().and_then(|i| self.shapes.get(i)).cloned();
        let area = egui::Area::new(Id::new("popover")).order(egui::Order::Foreground).fixed_pos(at).constrain(true);
        // the list of a button in the bottom row opens above it
        let area = match pop {
            Pop::Export => area.pivot(Align2::RIGHT_BOTTOM),
            Pop::Speed | Pop::Pointer | Pop::Sound => area.pivot(Align2::LEFT_BOTTOM),
            _ => area,
        };
        let resp = area.show(&ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(POPOVER)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(8))
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x4a, 0x4a, 0x4e)))
                .shadow(egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(90) });
            frame.show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                match pop {
                    Pop::Menu => {
                        let update = self.update.menu_label();
                        let items: [(&str, &str, u8); 12] = [
                            (tr("Open File…"), "Ctrl+O", 0),
                            (tr("Paste Image"), "Ctrl+V", 1),
                            (tr("Insert Image…"), "I", 8),
                            (tr("Take a Screenshot"), "Ctrl+A", 2),
                            (tr("Code Snippet"), "Ctrl+P", 3),
                            (tr("History"), "Ctrl+H", 11),
                            (tr("Recognition Languages"), "", 6),
                            (tr("Preferences"), "Ctrl+,", 7),
                            (tr("Keyboard Shortcuts"), "", 4),
                            (tr("Changelog"), "", 9),
                            (update.as_str(), "", 10),
                            (tr("About"), "", 5),
                        ];
                        ui.set_width(menu_width(ui, items.iter().map(|(label, key, _)| (*label, *key)), 0.0, 220.0));
                        // a picture is not laid over a recording
                        let film = self.video.open();
                        for (label, key, k) in items {
                            if k == 6 || k == 4 {
                                ui.separator();
                            }
                            if menu_item_enabled(ui, label, key, !(film && matches!(k, 1 | 3 | 8))) {
                                close = true;
                                match k {
                                    0 => self.open_dialog(),
                                    1 => {
                                        self.paste();
                                    }
                                    2 => self.start_capture(&ctx),
                                    3 => self.snippet.open = true,
                                    4 => self.dialog = Some(Dialog::Shortcuts),
                                    6 => self.open_models(None),
                                    7 => self.prefs_win.open = true,
                                    8 => self.insert_image_dialog(),
                                    9 => self.dialog = Some(Dialog::Changelog),
                                    10 => self.update.from_menu(&ctx),
                                    11 => self.open_history(),
                                    _ => self.dialog = Some(Dialog::About),
                                }
                            }
                        }
                    }
                    Pop::Shot => {
                        let items: [(&str, &str, u64); 4] = [
                            (tr("Take a Screenshot"), "Ctrl+A", 0),
                            (tr("With a 3-Second Delay"), "", 3),
                            (tr("With a 5-Second Delay"), "", 5),
                            (tr("With a 10-Second Delay"), "", 10),
                        ];
                        let record = tr("Record the Screen…");
                        let rows = items.iter().map(|(label, key, _)| (*label, *key)).chain(crate::record_view::AVAILABLE.then_some((record, "")));
                        ui.set_width(menu_width(ui, rows, 0.0, 220.0));
                        for (label, key, secs) in items {
                            if menu_item(ui, label, key) {
                                close = true;
                                match secs {
                                    0 => self.start_capture(&ctx),
                                    _ => self.start_countdown(&ctx, secs),
                                }
                            }
                        }
                        if crate::record_view::AVAILABLE {
                            ui.separator();
                            if menu_item(ui, record, "") {
                                close = true;
                                self.start_recording(&ctx);
                            }
                        }
                    }
                    Pop::Aspect => {
                        ui.set_width(130.0);
                        for (i, (name, _)) in ASPECTS.iter().enumerate() {
                            let name = tr(name);
                            let label = if i == self.settings.aspect { format!("✔  {name}") } else { format!("     {name}") };
                            if menu_item(ui, &label, "") {
                                self.settings.aspect = i;
                                self.dirty = true;
                                close = true;
                            }
                        }
                    }
                    Pop::FillPick(target) => {
                        let palette: &[Color32] = match target {
                            FillTarget::Shape => &FILL_PALETTE,
                            _ => &SOFT_PALETTE,
                        };
                        let cur = match target {
                            FillTarget::Shape => match &own {
                                Some(Shape::Rect { fill, .. } | Shape::Oval { fill, .. }) => *fill,
                                _ => self.shape_fill,
                            },
                            FillTarget::NumFill => match &own {
                                Some(Shape::Number { fill, .. }) => *fill,
                                _ => self.num_fill,
                            },
                            FillTarget::NumBorder => match &own {
                                Some(Shape::Number { border, .. }) => *border,
                                _ => self.num_border,
                            },
                            FillTarget::TextFill => match &own {
                                Some(Shape::Text { fill, .. }) => *fill,
                                _ => self.text_fill,
                            },
                            FillTarget::TextOutline => match &own {
                                Some(Shape::Text { outline, .. }) => *outline,
                                _ => self.text_outline,
                            },
                        };
                        let (row, _) = ui.allocate_exact_size(vec2(palette.len() as f32 * 42.0, 40.0), Sense::hover());
                        for (i, c) in palette.iter().enumerate() {
                            let center = pos2(row.left() + 21.0 + i as f32 * 42.0, row.center().y);
                            if cur == *c {
                                ui.painter().rect_stroke(Rect::from_center_size(center, vec2(36.0, 36.0)), CornerRadius::same(8), Stroke::new(1.5, Color32::from_rgb(0x70, 0x70, 0x76)), StrokeKind::Inside);
                            }
                            if color_dot(ui, center, 13.0, Id::new(("fillpick", i)), *c, false, true).clicked() {
                                let c = *c;
                                match target {
                                    // with Select only the selected object changes, not
                                    // what its tool draws next
                                    FillTarget::Shape => {
                                        if self.tool != Tool::Select {
                                            self.shape_fill = c;
                                        }
                                        self.restyle(|s| {
                                            if let Shape::Rect { fill, .. } | Shape::Oval { fill, .. } = s {
                                                *fill = c;
                                            }
                                        });
                                    }
                                    FillTarget::NumFill => {
                                        if self.tool != Tool::Select {
                                            self.num_fill = c;
                                        }
                                        self.restyle(|s| {
                                            if let Shape::Number { fill, .. } = s {
                                                *fill = c;
                                            }
                                        });
                                    }
                                    FillTarget::NumBorder => {
                                        if self.tool != Tool::Select {
                                            self.num_border = c;
                                        }
                                        self.restyle(|s| {
                                            if let Shape::Number { border, .. } = s {
                                                *border = c;
                                            }
                                        });
                                    }
                                    FillTarget::TextFill => {
                                        if self.tool != Tool::Select {
                                            self.text_fill = c;
                                        }
                                        self.restyle(|s| {
                                            if let Shape::Text { fill, .. } = s {
                                                *fill = c;
                                            }
                                        });
                                    }
                                    FillTarget::TextOutline => {
                                        if self.tool != Tool::Select {
                                            self.text_outline = c;
                                        }
                                        self.restyle(|s| {
                                            if let Shape::Text { outline, .. } = s {
                                                *outline = c;
                                            }
                                        });
                                    }
                                }
                                close = true;
                            }
                        }
                    }
                    Pop::TextFont => {
                        ui.set_width(150.0);
                        for f in FontChoice::ALL {
                            if menu_item(ui, f.label(), "") {
                                if self.tool != Tool::Select {
                                    self.text_font = f;
                                }
                                self.restyle(|s| {
                                    if let Shape::Text { font, .. } = s {
                                        *font = f;
                                    }
                                });
                                close = true;
                            }
                        }
                    }
                    Pop::GradPresets => {
                        let (grid, _) = ui.allocate_exact_size(vec2(232.0, 2.0 * 58.0), Sense::hover());
                        for (i, (name, a, b, ang)) in GRAD_PRESETS.iter().enumerate() {
                            let (cx, cy) = (i % 4, i / 4);
                            let r = Rect::from_min_size(grid.min + vec2(cx as f32 * 58.0 + 2.0, cy as f32 * 58.0 + 2.0), vec2(52.0, 52.0));
                            let resp = ui.interact(r, Id::new(("gp", i)), Sense::click());
                            let mut mesh = egui::Mesh::default();
                            let rad = ang.to_radians();
                            let dir = vec2(rad.cos(), rad.sin());
                            for corner in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()] {
                                let t = ((corner - r.center()).dot(dir) / (r.width() * 1.0) + 0.5).clamp(0.0, 1.0);
                                mesh.colored_vertex(corner, lerp_color(*a, *b, t));
                            }
                            mesh.add_triangle(0, 1, 2);
                            mesh.add_triangle(0, 2, 3);
                            ui.painter().add(mesh);
                            cover_corners(ui, r, 10.0, POPOVER);
                            if resp.hovered() {
                                ui.painter().rect_stroke(r, CornerRadius::same(10), Stroke::new(2.0, TEXT), StrokeKind::Inside);
                            }
                            if resp.on_hover_text(*name).clicked() {
                                self.settings.grad.a = *a;
                                self.settings.grad.b = *b;
                                self.settings.grad.angle = *ang;
                                self.dirty = true;
                                close = true;
                            }
                        }
                    }
                    Pop::ImagePresets => {
                        let (grid, _) = ui.allocate_exact_size(vec2(232.0, 2.0 * 76.0), Sense::hover());
                        for i in 0..self.bg_presets.len() {
                            let (cx, cy) = (i % 2, i / 2);
                            let r = Rect::from_min_size(grid.min + vec2(cx as f32 * 117.0 + 2.0, cy as f32 * 76.0 + 2.0), vec2(112.0, 70.0));
                            let resp = ui.interact(r, Id::new(("ip", i)), Sense::click());
                            let tex = self.bg_preset_tex[i].id();
                            ui.painter().add(egui::Shape::Rect(
                                egui::epaint::RectShape::filled(r, CornerRadius::same(8), Color32::WHITE).with_texture(tex, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
                            ));
                            if resp.hovered() {
                                ui.painter().rect_stroke(r, CornerRadius::same(8), Stroke::new(2.0, TEXT), StrokeKind::Inside);
                            }
                            if resp.on_hover_text(sample::BG_PRESET_NAMES[i]).clicked() {
                                self.settings.bg_image = Some(self.bg_presets[i].clone());
                                self.dirty = true;
                                close = true;
                            }
                        }
                    }
                    Pop::Export => {
                        use crate::video_view::Export;
                        let sizes = self.video.export_sizes();
                        let mut rows = vec![(tr("Frame to the Editor").to_string(), Export::Frame)];
                        rows.extend(sizes.iter().map(|s| (trf("GIF, {} × {}", &[&s[0], &s[1]]), Export::Gif(*s))));
                        // a copy as large as the recording is the recording
                        rows.extend(sizes.iter().skip(1).map(|s| (trf("Smaller Copy, {} × {}", &[&s[0], &s[1]]), Export::Copy(*s))));
                        let all = rows.iter().map(|(label, _)| label.as_str()).chain([tr("Open in Another Program"), tr("Show in Folder")]);
                        ui.set_width(menu_width(ui, all.map(|label| (label, "")), 0.0, 200.0));
                        for (n, (label, what)) in rows.iter().enumerate() {
                            if n == 1 || n == 1 + sizes.len() {
                                ui.separator();
                            }
                            if menu_item(ui, label, "") {
                                close = true;
                                let event = self.video.export(*what);
                                self.video_event(&ctx, event);
                            }
                        }
                        // the file itself, in another program and where it lies
                        ui.separator();
                        for (label, folder) in [(tr("Open in Another Program"), false), (tr("Show in Folder"), true)] {
                            if menu_item(ui, label, "") {
                                close = true;
                                let event = self.video.open_outside(folder);
                                self.video_event(&ctx, event);
                            }
                        }
                    }
                    Pop::Speed => {
                        let now = self.video.speed();
                        ui.set_width(120.0);
                        for rate in self.video.speeds() {
                            let label = crate::video_view::times(*rate);
                            if menu_item_icon(ui, if now == Some(*rate) { ic::CHECK } else { "" }, &label, "") {
                                close = true;
                                self.video.set_speed(*rate);
                            }
                        }
                    }
                    Pop::Pointer => {
                        // a light on the pointer or not, and how large the picture is shown
                        // around it: the list stays open, for both can be set
                        if let Some((light, zoom)) = self.video.pointer() {
                            let zooms: Vec<(u32, String)> = self.video.zooms().iter().map(|z| (*z, if *z == 100 { tr("No Zoom").to_string() } else { trf("Zoom {}", &[&crate::video_view::times(*z)]) })).collect();
                            ui.set_width(menu_width(ui, zooms.iter().map(|(_, label)| (label.as_str(), "")).chain([(tr("Highlight the Pointer"), "")]), 26.0, 180.0));
                            if menu_item_icon(ui, if light { ic::CHECK } else { "" }, tr("Highlight the Pointer"), "") {
                                self.video.set_pointer(!light, zoom);
                            }
                            ui.separator();
                            for (z, label) in &zooms {
                                if menu_item_icon(ui, if zoom == *z { ic::CHECK } else { "" }, label, "") {
                                    self.video.set_pointer(light, *z);
                                }
                            }
                        } else {
                            close = true;
                        }
                    }
                    Pop::Sound => {
                        // the piece of the sound that is chosen, or the one the recording
                        // stands in, muted or not, cut in two, and the whole sound off: the
                        // list stays open, for more than one can be done
                        // a voice is said anew over the piece, or taken away from it again; the
                        // list closes while one is said
                        if let (Some((muted, off)), Some((can_dub, false))) = (self.video.sound(), self.video.dubbing()) {
                            let voiced = self.video.voiced();
                            let rows = [(tr("Mute This Piece"), "M"), (tr("Cut the Sound in Two Here"), ""), (tr("No Sound in the Whole Recording"), ""), (tr("Record a New Voice Over This Piece"), "V"), (tr("Remove the New Voice"), "")];
                            ui.set_width(menu_width(ui, rows.iter().copied(), 26.0, 200.0));
                            if menu_item_icon(ui, if muted { ic::CHECK } else { "" }, rows[0].0, rows[0].1) {
                                self.video.set_muted(!muted);
                            }
                            if menu_item_icon(ui, "", rows[1].0, rows[1].1) {
                                self.video.split_sound();
                            }
                            ui.separator();
                            if ui.add_enabled_ui(can_dub, |ui| menu_item_icon(ui, ic::MICROPHONE, rows[3].0, rows[3].1)).inner {
                                if let Some(crate::video_view::Event::Toast(t)) = self.video.dub() {
                                    self.show_toast(t);
                                }
                                close = true;
                            }
                            if voiced && menu_item_icon(ui, "", rows[4].0, rows[4].1) {
                                self.video.undub();
                            }
                            ui.separator();
                            if menu_item_icon(ui, if off { ic::CHECK } else { "" }, rows[2].0, rows[2].1) {
                                self.video.set_sound_off(!off);
                            }
                        } else {
                            close = true;
                        }
                    }
                    Pop::Context => {
                        let rows = [
                            (tr("Edit Text"), tr("Double-click")),
                            (tr("Fit Box to Text"), ""),
                            (tr("Reset Rotation"), ""),
                            (tr("Crop Picture"), tr("Double-click")),
                            (tr("Copy"), "Ctrl+C"),
                            (tr("Duplicate"), "Ctrl+D"),
                            (tr("Bring to Front"), "Ctrl+]"),
                            (tr("Send to Back"), "Ctrl+["),
                            (tr("Delete"), "Delete"),
                        ];
                        ui.set_width(menu_width(ui, rows.into_iter(), 24.0, 220.0));
                        let Some(sel) = self.selected.filter(|i| *i < self.shapes.len()) else {
                            close = true;
                            return;
                        };
                        let is_text = matches!(self.shapes[sel], Shape::Text { .. });
                        let is_picture = matches!(self.shapes[sel], Shape::Image { .. });
                        let has_color = !matches!(self.shapes[sel], Shape::Censor { .. } | Shape::Image { .. });
                        if has_color {
                            let palette: &[Color32] = match self.shapes[sel] {
                                Shape::Text { .. } | Shape::Number { .. } => &TEXT_PALETTE,
                                Shape::Highlight { .. } => &HL_PALETTE,
                                _ => &PALETTE,
                            };
                            let cur = shape_color(&self.shapes[sel]);
                            let (row, _) = ui.allocate_exact_size(vec2(220.0, 34.0), Sense::hover());
                            for (i, c) in palette.iter().enumerate() {
                                let center = pos2(row.left() + 17.0 + i as f32 * 37.0, row.center().y);
                                let shown = if matches!(self.shapes[sel], Shape::Highlight { .. }) { soft(*c) } else { *c };
                                let selc = cur.map(|k| k.r() == c.r() && k.g() == c.g() && k.b() == c.b()).unwrap_or(false);
                                if color_dot(ui, center, 11.0, Id::new(("ctxpal", i)), shown, selc, true).clicked() {
                                    self.push_undo();
                                    let c = *c;
                                    self.apply_to_selected(|s| set_shape_color(s, c));
                                }
                            }
                            ui.separator();
                        }
                        if is_text && menu_item_icon(ui, ic::PENCIL_SIMPLE, tr("Edit Text"), tr("Double-click")) {
                            close = true;
                            self.begin_text_edit(sel);
                        }
                        let boxed = matches!(self.shapes[sel], Shape::Text { area, .. } if area != [0.0, 0.0]);
                        if boxed && menu_item_icon(ui, ic::ARROWS_IN, tr("Fit Box to Text"), "") {
                            close = true;
                            self.push_undo();
                            self.apply_to_selected(|s| {
                                edit_text(s, |s| {
                                    if let Shape::Text { area, .. } = s {
                                        *area = [0.0, 0.0];
                                    }
                                })
                            });
                        }
                        let is_turned = self.shapes[sel].angle() != 0.0;
                        if is_turned && menu_item_icon(ui, ic::ARROW_COUNTER_CLOCKWISE, tr("Reset Rotation"), "") {
                            close = true;
                            self.push_undo();
                            self.apply_to_selected(|s| {
                                if let Some(angle) = s.angle_mut() {
                                    *angle = 0.0;
                                }
                            });
                        }
                        if is_picture && menu_item_icon(ui, ic::CROP, tr("Crop Picture"), tr("Double-click")) {
                            close = true;
                            self.begin_obj_crop(sel);
                        }
                        if menu_item_icon(ui, ic::COPY, tr("Copy"), "Ctrl+C") {
                            close = true;
                            // the screenshot itself is copied with all that is on it, as by the key
                            if !self.copy_selected() {
                                self.copy_image();
                            }
                        }
                        if menu_item_icon(ui, ic::COPY_SIMPLE, tr("Duplicate"), "Ctrl+D") {
                            close = true;
                            self.duplicate_selected();
                        }
                        let last = self.shapes.len() - 1;
                        if menu_item_icon_enabled(ui, ic::STACK_PLUS, tr("Bring to Front"), "Ctrl+]", sel != last) {
                            close = true;
                            self.restack_selected(true);
                        }
                        if menu_item_icon_enabled(ui, ic::STACK_MINUS, tr("Send to Back"), "Ctrl+[", sel != 0) {
                            close = true;
                            self.restack_selected(false);
                        }
                        ui.separator();
                        if menu_item_icon(ui, ic::TRASH, tr("Delete"), "Delete") {
                            close = true;
                            self.delete_selected();
                        }
                    }
                    Pop::Custom(target) => {
                        let mut c = match target {
                            // a clear sheet has no colour to start from
                            ColorTarget::Sheet if self.sheet.a() == 0 => Color32::WHITE,
                            ColorTarget::Sheet => self.sheet,
                            ColorTarget::Tool => own.as_ref().and_then(shape_color).unwrap_or(self.tool_color[self.tool as usize]),
                            ColorTarget::Solid => self.settings.solid,
                            ColorTarget::GradA => self.settings.grad.a,
                            ColorTarget::GradB => self.settings.grad.b,
                        };
                        let before = c;
                        let mut changed = color_picker(ui, &mut c, &mut self.dropper);
                        if let Some(d) = self.dropped.take() {
                            c = d;
                            changed = true;
                        }
                        if changed && c != before {
                            match target {
                                ColorTarget::Sheet => {
                                    // one opening of the picker is one step back
                                    if self.picker_undo != self.pop_opened_frame {
                                        self.picker_undo = self.pop_opened_frame;
                                        self.push_undo();
                                    }
                                    self.sheet = c;
                                }
                                ColorTarget::Tool => {
                                    if self.tool != Tool::Select {
                                        self.tool_color[self.tool as usize] = c;
                                    }
                                    match self.option_target() {
                                        // the colour follows the pointer through the picker:
                                        // one opening of it is one step back
                                        Some(i) if self.editing_text != Some(i) => {
                                            if self.picker_undo != self.pop_opened_frame {
                                                self.picker_undo = self.pop_opened_frame;
                                                self.push_undo();
                                            }
                                            if let Some(s) = self.shapes.get_mut(i) {
                                                set_shape_color(s, c);
                                            }
                                        }
                                        Some(_) => self.restyle(|s| set_shape_color(s, c)),
                                        None => self.apply_to_selected(|s| set_shape_color(s, c)),
                                    }
                                }
                                ColorTarget::Solid => self.settings.solid = c,
                                ColorTarget::GradA => self.settings.grad.a = c,
                                ColorTarget::GradB => self.settings.grad.b = c,
                            }
                            self.dirty = true;
                        }
                    }
                }
            });
        });
        self.pop_rect = Some(resp.response.rect);
        let clicked_outside = ctx.input(|i| i.pointer.any_pressed())
            && ctx.input(|i| i.pointer.interact_pos()).map(|p| !resp.response.rect.contains(p) && !(dropping && self.seen_rect.contains(p))).unwrap_or(false)
            && self.frame_no > self.pop_opened_frame;
        if clicked_outside {
            self.pop_just_closed = Some(pop);
        }
        if close || clicked_outside {
            self.pop = None;
        }
    }

    fn text_popover(&mut self, ui: &mut Ui) {
        let Some(i) = self.editing_text else { return };
        if !matches!(self.shapes.get(i), Some(Shape::Text { .. })) {
            self.editing_text = None;
            return;
        }
        let ctx = ui.ctx().clone();
        let b = self.shapes[i].bounds();
        let anchor = self.to_screen([(b[0] + b[2]) / 2.0, b[3]]);
        let at = anchor + vec2(-125.0, 12.0);
        let mut done = false;
        let resp = egui::Area::new(Id::new("text-pop")).order(egui::Order::Foreground).fixed_pos(at).constrain(true).show(&ctx, |ui| {
            egui::Frame::new()
                .fill(POPOVER)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(8))
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x4a, 0x4a, 0x4e)))
                .show(ui, |ui| {
                    ui.set_width(234.0);
                    let te = egui::TextEdit::multiline(&mut self.text_buf)
                        .id(Id::new("text-edit"))
                        .desired_rows(2)
                        .desired_width(234.0)
                        .hint_text(tr("Text"))
                        .font(regular(14.0))
                        .frame(egui::Frame::new().fill(Color32::from_rgb(0x2e, 0x2e, 0x32)).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(8)));
                    let r = ui.add(te);
                    if !r.has_focus() && ctx.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    if r.changed() {
                        let t = self.text_buf.clone();
                        // a turned text keeps the place where it starts as it grows
                        if let Some(s) = self.shapes.get_mut(i) {
                            edit_text(s, |s| {
                                if let Shape::Text { text, .. } = s {
                                    *text = t;
                                }
                            });
                        }
                        self.dirty = true;
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let cur = if let Some(Shape::Text { size, .. }) = self.shapes.get(i) { *size * self.disp_scale } else { 22.0 };
                        ui.label(egui::RichText::new(format!("{:.0}", cur)).font(regular(14.0)).color(TEXT));
                        ui.add_space((ui.available_width() - 120.0).max(0.0));
                        let mut nv = cur;
                        if ui.add(egui::Button::new(egui::RichText::new(ic::MINUS).font(icon_font(14.0))).min_size(vec2(34.0, 30.0))).clicked() {
                            nv = (cur - 2.0).max(TEXT_MIN);
                        }
                        if ui.add(egui::Button::new(egui::RichText::new(ic::PLUS).font(icon_font(14.0))).min_size(vec2(34.0, 30.0))).clicked() {
                            nv = (cur + 2.0).min(TEXT_MAX);
                        }
                        if (nv - cur).abs() > 0.01 {
                            self.text_size = nv;
                            let sc = self.disp_scale;
                            if let Some(s) = self.shapes.get_mut(i) {
                                edit_text(s, |s| {
                                    if let Shape::Text { size, .. } = s {
                                        *size = nv / sc;
                                    }
                                });
                            }
                            self.dirty = true;
                        }
                        if ui.add(egui::Button::new(egui::RichText::new(ic::CHECK).font(icon_font(14.0))).min_size(vec2(34.0, 30.0))).on_hover_text(tr("Done")).clicked() {
                            done = true;
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        // any angle: pulled like a slider or typed after a click
                        let cur = if let Some(Shape::Text { angle, .. }) = self.shapes.get(i) { *angle } else { 0.0 };
                        ui.label(egui::RichText::new(tr("Angle")).font(regular(14.0)).color(TEXT));
                        ui.add_space((ui.available_width() - 120.0).max(0.0));
                        let mut nv = cur;
                        ui.add_sized(vec2(72.0, 30.0), egui::DragValue::new(&mut nv).speed(1.0).range(-360.0..=360.0).max_decimals(1).suffix("°")).on_hover_text(tr("Drag to turn the text, or click and type the angle"));
                        if ui.add(egui::Button::new(egui::RichText::new(ic::ARROW_COUNTER_CLOCKWISE).font(icon_font(14.0))).min_size(vec2(34.0, 30.0))).on_hover_text(tr("Upright again")).clicked() {
                            nv = 0.0;
                        }
                        if (nv - cur).abs() > 0.001 {
                            if let Some(Shape::Text { angle, .. }) = self.shapes.get_mut(i) {
                                *angle = normal_angle(nv);
                            }
                            self.dirty = true;
                        }
                    });
                });
        });
        // the frame of the text may reach past the picture, and it is still part of the text
        // and so is the handle that turns it, which stands out of the frame
        let frame = Rect::from_two_pos(self.to_screen([b[0], b[1]]), self.to_screen([b[2], b[3]])).expand(TURN_REACH + 12.0);
        // nor does a press on the options of the text, or in a popover they open, end the writing
        let options = |p: Pos2| self.options_rect.contains(p) || self.pop_rect.is_some_and(|r| r.contains(p));
        let outside = ctx.input(|i| i.pointer.any_pressed())
            && ctx.input(|i| i.pointer.interact_pos()).map(|p| !resp.response.rect.contains(p) && !self.seen_rect.contains(p) && !frame.contains(p) && !options(p)).unwrap_or(false);
        if done || outside {
            self.finish_text();
        }
    }

    fn dialogs(&mut self, ui: &mut Ui, full: Rect) {
        let Some(d) = &self.dialog else { return };
        if let Dialog::GrowSheet(grown) = *d {
            self.grow_sheet_dialog(ui, full, grown);
            return;
        }
        let ctx = ui.ctx().clone();
        let shortcuts = matches!(d, Dialog::Shortcuts);
        let changelog = matches!(d, Dialog::Changelog);
        let (title, body): (&str, String) = match d {
            Dialog::Shortcuts => (
                tr("Keyboard Shortcuts"),
                [
                    (tr("Open image"), "Ctrl+O"),
                    (tr("Paste a picture, over the open one"), "Ctrl+V"),
                    (tr("Paste in place of the open picture"), "Ctrl+Shift+V"),
                    (tr("Take a screenshot"), "Ctrl+A"),
                    (tr("Save"), "Ctrl+S"),
                    (tr("Copy picture"), "Ctrl+C"),
                    (tr("Copy / paste the selected annotation"), "Ctrl+C / Ctrl+V"),
                    (tr("Open in another app"), "Ctrl+M"),
                    (tr("Code snippet"), "Ctrl+P"),
                    (tr("History"), "Ctrl+H"),
                    (tr("Preferences"), "Ctrl+,"),
                    (tr("Undo / Redo"), "Ctrl+Z / Ctrl+Shift+Z"),
                    (tr("Delete selected annotation"), "Delete"),
                    (tr("Duplicate selected annotation"), "Ctrl+D"),
                    (tr("Bring to front / send to back"), "Ctrl+] / Ctrl+["),
                    (tr("Annotation menu"), tr("right-click (Select tool)")),
                    (tr("Insert a picture / cut a band out"), "I / X"),
                    (tr("Crop a picture on the sheet"), tr("double-click")),
                    (tr("Crop / reset crop"), "Ctrl+R / Ctrl+Shift+R"),
                    (tr("Crop frame: a square / about its middle"), tr("hold Shift / Alt")),
                    (tr("Cut Out: a band the other way"), tr("hold Shift")),
                    (tr("Zoom in / out / reset"), "Ctrl++ / Ctrl+− / Ctrl+0"),
                    (tr("Tools"), tr("0–9 or S P T L A R O H C N")),
                    (tr("Straight lines, squares"), tr("hold Shift")),
                    (tr("Tool size: smaller / larger"), "[ / ]"),
                    (tr("Quit"), "Ctrl+Q"),
                ]
                .iter()
                .map(|(a, b)| format!("{a}\t{b}"))
                .collect::<Vec<_>>()
                .join("\n"),
            ),
            Dialog::Changelog => (tr("Changelog"), String::new()),
            Dialog::About => (
                tr("About"),
                format!("{APP_NAME} {}\n{}", env!("CARGO_PKG_VERSION"), tr("Make screenshots ready to share: backgrounds, padding, shadows and annotations.\nWorks on Windows, macOS and Linux.\n\nFonts: Inter (SIL Open Font License), DejaVu Sans Mono, Phosphor icons (MIT).\n\nCopyright (C) 2026 Alexey Lovchikov. Free software under the GNU General Public License, version 3 or later; it comes with no warranty.")),
            ),
            Dialog::Ocr { view, .. } => match view {
                OcrView::Running => (tr("Text Extraction"), tr("Reading the text…").into()),
                OcrView::Text(t) => (tr("Extracted Text"), t.clone()),
                OcrView::Nothing => (tr("Text Extraction"), tr("No text was found in this picture. If it is written in a language that isn't ticked, tick that language and try again.").into()),
                OcrView::Failed(e) => (tr("Text Extraction"), e.clone()),
            },
            Dialog::GrowSheet(_) => unreachable!("shown by grow_sheet_dialog"),
        };
        let ocr_langs: Option<String> = if let Dialog::Ocr { langs, .. } = d { Some(langs.clone()) } else { None };
        let ocr_running = matches!(d, Dialog::Ocr { view: OcrView::Running, .. });
        let is_ocr_text = matches!(d, Dialog::Ocr { view: OcrView::Text(_), .. });
        let mut to_models = false;
        modal_shade(&ctx, "dialog-shade", full, 120);
        let mut close = false;
        let mut copy: Option<String> = None;
        egui::Area::new(Id::new("dialog")).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(&ctx, |ui| {
            egui::Frame::new()
                .fill(SIDEBAR)
                .corner_radius(CornerRadius::same(14))
                .inner_margin(egui::Margin::same(20))
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x4a, 0x4a, 0x4e)))
                .show(ui, |ui| {
                    // the changelog is a long read: it gets a wider window, as high as fits; the
                    // list of the keys has two columns
                    ui.set_width(if changelog { 600.0f32.min(full.width() - 80.0) } else if shortcuts { 590.0f32.min(full.width() - 80.0) } else { 440.0 });
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(title).font(bold(16.0)).color(TEXT));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new(egui::RichText::new(ic::X).font(icon_font(14.0))).corner_radius(CornerRadius::same(14))).clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(10.0);
                    if changelog {
                        crate::changelog::body(ui, (full.height() - 150.0).clamp(160.0, 560.0));
                    } else if shortcuts {
                        // the list is taller than a small window
                        let room = (full.height() - 150.0).max(160.0);
                        egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
                            egui::Grid::new("keys").num_columns(2).spacing(vec2(24.0, 8.0)).show(ui, |ui| {
                                for line in body.lines() {
                                    let mut it = line.split('\t');
                                    ui.label(egui::RichText::new(it.next().unwrap_or("")).font(regular(14.0)).color(TEXT));
                                    ui.label(egui::RichText::new(i18n::keys(it.next().unwrap_or(""))).font(semibold(13.0)).color(DIM));
                                    ui.end_row();
                                }
                            });
                        });
                    } else if ocr_running {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(18.0).color(TEXT));
                            ui.label(egui::RichText::new(&body).font(regular(14.0)).color(TEXT));
                        });
                    } else {
                        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(egui::RichText::new(&body).font(regular(14.0)).color(TEXT));
                        });
                    }
                    if let Some(langs) = &ocr_langs {
                        if !langs.is_empty() {
                            ui.add_space(10.0);
                            ui.label(egui::RichText::new(trf("Read as: {}", &[&langs])).font(regular(12.5)).color(DIM));
                        }
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if is_ocr_text && ui.add(egui::Button::new(egui::RichText::new(tr("Copy Text")).font(bold(14.0))).fill(ACCENT).corner_radius(CornerRadius::same(16)).min_size(vec2(120.0, 34.0))).clicked() {
                                copy = Some(body.clone());
                            }
                            if !ocr_running && ui.add(egui::Button::new(egui::RichText::new(tr("Languages…")).font(bold(14.0))).fill(BTN).corner_radius(CornerRadius::same(16)).min_size(vec2(120.0, 34.0))).clicked() {
                                to_models = true;
                            }
                        });
                    }
                });
        });
        if let Some(t) = copy {
            if let Some(cb) = self.clipboard.as_mut() {
                let _ = cb.set_text(t);
            }
            self.show_toast(tr("Text Copied"));
        }
        if to_models {
            self.dialog = None;
            self.open_models(None);
        } else if close {
            self.close_dialog();
        }
    }

    /// Asks whether the sheet should grow to `grown`, to take in a shape drawn past it.
    fn grow_sheet_dialog(&mut self, ui: &mut Ui, full: Rect, grown: Frame) {
        let ctx = ui.ctx().clone();
        modal_shade(&ctx, "dialog-shade", full, 120);
        let (mut grow, mut close) = (false, false);
        egui::Area::new(Id::new("grow-sheet")).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(&ctx, |ui| {
            egui::Frame::new()
                .fill(SIDEBAR)
                .corner_radius(CornerRadius::same(14))
                .inner_margin(egui::Margin::same(20))
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x4a, 0x4a, 0x4e)))
                .show(ui, |ui| {
                    ui.set_width(400.0);
                    ui.label(egui::RichText::new(tr("Enlarge the Canvas?")).font(bold(16.0)).color(TEXT));
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new(tr("The drawing goes beyond the edge of the canvas. Enlarge the canvas to fit it?")).font(regular(14.0)).color(TEXT));
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if ui.add(egui::Button::new(egui::RichText::new(tr("Enlarge")).font(bold(14.0))).fill(ACCENT).corner_radius(CornerRadius::same(16)).min_size(vec2(120.0, 34.0))).clicked() {
                            grow = true;
                        }
                        if ui.add(egui::Button::new(egui::RichText::new(tr("Keep Size")).font(bold(14.0))).fill(BTN).corner_radius(CornerRadius::same(16)).min_size(vec2(120.0, 34.0))).clicked() {
                            close = true;
                        }
                    });
                });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            grow = true;
        }
        if grow {
            // a step of its own: undo takes the sheet back first, then the shape
            self.push_undo();
            let [bw, bh] = self.base.unwrap_or([1, 1]);
            self.crop = (grown != [0, 0, bw as i32, bh as i32]).then_some(grown);
            self.dirty = true;
            self.dialog = None;
        } else if close {
            self.dialog = None;
        }
    }

    fn close_dialog(&mut self) {
        // Nobody is waiting for the answer any more, so a recognition still running is let go.
        if matches!(self.dialog, Some(Dialog::Ocr { view: OcrView::Running, .. })) {
            self.ocr_rx = None;
        }
        self.dialog = None;
    }

    // ------------------------------------------------------------ language models window

    fn models_ui(&mut self, ui: &mut Ui, full: Rect) {
        if !self.models_win.open {
            return;
        }
        let ctx = ui.ctx().clone();
        modal_shade(&ctx, "models-shade", full, 130);
        let w = (full.width() - 40.0).min(520.0);
        let h = (full.height() - 40.0).min(600.0);
        let rect = Rect::from_center_size(full.center(), vec2(w, h));
        let mut close = false;
        let mut download: Option<&'static str> = None;
        let mut cancel: Option<&'static str> = None;
        let mut delete: Option<&'static str> = None;
        let mut toggle: Option<&'static str> = None;
        let mut open_folder = false;
        egui::Area::new(Id::new("models")).order(egui::Order::Foreground).fixed_pos(rect.min).show(&ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::click());
            let painter = ui.painter().clone();
            painter.rect_filled(r, CornerRadius::same(14), Color32::from_rgb(0x24, 0x24, 0x28));
            painter.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0, Color32::from_rgb(0x44, 0x44, 0x48)), StrokeKind::Inside);
            painter.text(pos2(r.center().x, r.top() + 24.0), Align2::CENTER_CENTER, tr("Recognition Languages"), bold(15.0), TEXT);
            if round_icon_button(ui, Rect::from_center_size(pos2(r.right() - 28.0, r.top() + 24.0), vec2(26.0, 26.0)), Id::new("models-x"), ic::X, 13.0, false, Some(Color32::from_rgb(0x3a, 0x3a, 0x3e)), true).clicked() {
                close = true;
            }
            let inner = Rect::from_min_max(pos2(r.left() + 18.0, r.top() + 48.0), pos2(r.right() - 18.0, r.bottom() - 14.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
            let ui = &mut ui;
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            ui.label(egui::RichText::new(tr("Skrinchik reads text in a picture with a model for each language. Download the ones you need; the ticked ones are used by Extract text.")).font(regular(13.0)).color(DIM));
            if let Some(notice) = &self.models_win.notice {
                egui::Frame::new().fill(Color32::from_rgb(0x4a, 0x3a, 0x1e)).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::symmetric(12, 9)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(egui::RichText::new(notice).font(regular(13.0)).color(Color32::from_rgb(0xff, 0xe2, 0xb0)));
                });
            }
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.models_win.query)
                    .id(Id::new("models-search"))
                    .hint_text(egui::RichText::new(trf("{}  Search {} languages", &[&ic::MAGNIFYING_GLASS, &models::CATALOG.len()])).color(DIM))
                    .font(regular(14.0))
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(10, 8)),
            );
            if self.models_win.focus_search {
                self.models_win.focus_search = false;
                search.request_focus();
            }

            // The footer is laid out first so the list can take the rest.
            let footer_h = 30.0;
            let list_h = (ui.available_height() - footer_h - 8.0).max(60.0);
            let mut list = models::search(&self.models_win.query);
            // what is on this computer, or on its way, comes first
            list.sort_by_key(|m| !(self.installed.contains(&m.code) || self.downloads.iter().any(|d| d.code == m.code)));
            let no_folder = self.tessdata.is_none();
            egui::ScrollArea::vertical().id_salt("models-list").max_height(list_h).min_scrolled_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if list.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| ui.label(egui::RichText::new(tr("No language matches the search.")).font(regular(14.0)).color(DIM)));
                }
                for (i, m) in list.iter().enumerate() {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    let p = ui.painter().clone();
                    if i > 0 {
                        p.hline(row.x_range(), row.top(), Stroke::new(1.0, Color32::from_rgb(0x34, 0x34, 0x38)));
                    }
                    let installed = self.installed.contains(&m.code);
                    let job = self.downloads.iter().find(|d| d.code == m.code);
                    let ticked = installed && self.ocr_langs.contains(&m.code);
                    let cy = row.center().y;

                    // tick box: which installed languages to read
                    let box_r = Rect::from_center_size(pos2(row.left() + 16.0, cy), vec2(20.0, 20.0));
                    if installed {
                        let resp = ui.interact(box_r.expand(6.0), Id::new(("model-use", m.code)), Sense::click());
                        if ticked {
                            p.rect_filled(box_r, CornerRadius::same(6), ACCENT);
                            icon(ui, box_r.center(), ic::CHECK, 14.0, TEXT);
                        } else {
                            p.rect_stroke(box_r, CornerRadius::same(6), Stroke::new(1.5, if resp.hovered() { TEXT } else { DIM }), StrokeKind::Inside);
                        }
                        if resp.on_hover_text(if ticked { tr("Used when extracting text") } else { tr("Not used when extracting text") }).clicked() {
                            toggle = Some(m.code);
                        }
                    }

                    let text_x = row.left() + 40.0;
                    p.text(pos2(text_x, cy - 9.0), Align2::LEFT_CENTER, tr(m.name), regular(14.0), if installed || job.is_some() { TEXT } else { Color32::from_gray(0xd8) });
                    let second = if m.native.is_empty() { m.code.to_string() } else { format!("{}  ·  {}", m.native, m.code) };
                    p.text(pos2(text_x, cy + 10.0), Align2::LEFT_CENTER, second, regular(12.0), DIM);

                    let btn_c = pos2(row.right() - 20.0, cy);
                    let btn_r = Rect::from_center_size(btn_c, vec2(30.0, 30.0));
                    if let Some(job) = job {
                        let done = job.progress.done.load(std::sync::atomic::Ordering::Relaxed);
                        let t = (done as f32 / m.size as f32).clamp(0.0, 1.0);
                        let bar = Rect::from_min_size(pos2(row.right() - 46.0 - 110.0, cy - 2.0), vec2(110.0, 4.0));
                        p.rect_filled(bar, CornerRadius::same(2), SWITCH_OFF);
                        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * t, bar.height())), CornerRadius::same(2), ACCENT);
                        p.text(pos2(bar.left() - 10.0, cy), Align2::RIGHT_CENTER, format!("{:.0}%", t * 100.0), regular(12.5), DIM);
                        if round_icon_button(ui, btn_r, Id::new(("model-cancel", m.code)), ic::X, 15.0, false, Some(BTN), true).on_hover_text(tr("Cancel the download")).clicked() {
                            cancel = Some(m.code);
                        }
                    } else if installed {
                        p.text(pos2(row.right() - 46.0, cy), Align2::RIGHT_CENTER, trf("{}  Installed  ·  {}", &[&ic::CHECK_CIRCLE, &models::human_size(m.size)]), regular(12.5), Color32::from_rgb(0x8f, 0xf0, 0xa4));
                        if round_icon_button(ui, btn_r, Id::new(("model-del", m.code)), ic::TRASH, 16.0, false, None, true).on_hover_text(tr("Delete this model from the computer")).clicked() {
                            delete = Some(m.code);
                        }
                    } else {
                        p.text(pos2(row.right() - 46.0, cy), Align2::RIGHT_CENTER, models::human_size(m.size), regular(12.5), DIM);
                        if round_icon_button(ui, btn_r, Id::new(("model-get", m.code)), ic::DOWNLOAD_SIMPLE, 16.0, false, Some(BTN), !no_folder).on_hover_text(trf("Download ({})", &[&models::human_size(m.size)])).clicked() {
                            download = Some(m.code);
                        }
                    }
                }
            });

            let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - footer_h), inner.max);
            let where_to = match &self.tessdata {
                Some(_) => tr("Models come from the Tesseract project (tessdata_fast collection).").to_string(),
                None => tr("This system gives the app no folder of its own, so models can't be downloaded.").to_string(),
            };
            let folder_w = if self.tessdata.is_some() { (ui.painter().layout_no_wrap(tr("Open Folder").to_string(), bold(15.0), TEXT).size().x + 30.0).max(104.0) } else { 0.0 };
            let galley = ui.painter().layout(where_to, regular(11.5), DIM, foot.width() - folder_w - 10.0);
            ui.painter().galley(pos2(foot.left(), foot.center().y - galley.size().y / 2.0), galley, DIM);
            if self.tessdata.is_some() {
                let br = Rect::from_min_max(pos2(foot.right() - folder_w, foot.top()), foot.max);
                let tip = self.tessdata.as_ref().map(|d| trf("The models are kept in {}", &[&d.display()])).unwrap_or_default();
                if pill_button(ui, br, Id::new("models-folder"), tr("Open Folder"), None, BTN, BTN_HOVER, 15.0).on_hover_text(tip).clicked() {
                    open_folder = true;
                }
            }
        });
        if let Some(code) = download {
            self.models_win.notice = None;
            self.start_download(code, &ctx);
        }
        if let Some(code) = cancel {
            // The thread notices the flag at its next read; the row goes back at once.
            if let Some(i) = self.downloads.iter().position(|d| d.code == code) {
                self.downloads.remove(i).progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        if let Some(code) = delete {
            self.models_win.notice = None;
            self.delete_model(code);
        }
        if let Some(code) = toggle {
            self.models_win.notice = None;
            if self.ocr_langs.contains(&code) {
                self.ocr_langs.retain(|c| *c != code);
            } else {
                self.ocr_langs.push(code);
            }
            self.save_langs();
        }
        if open_folder {
            if let Some(dir) = self.tessdata.clone() {
                let _ = std::fs::create_dir_all(&dir);
                if !open_with_system(&dir) {
                    self.show_toast(trf("Models folder: {}", &[&dir.display()]));
                }
            }
        }
        if close {
            self.models_win.open = false;
        }
    }

    fn snippet_ui(&mut self, ui: &mut Ui, full: Rect) {
        if !self.snippet.open {
            return;
        }
        let ctx = ui.ctx().clone();
        modal_shade(&ctx, "snippet-shade", full, 130);
        let w = (full.width() - 40.0).min(712.0);
        let h = (full.height() - 40.0).min(606.0);
        let rect = Rect::from_center_size(full.center(), vec2(w, h));
        let mut export = false;
        let mut close = false;
        egui::Area::new(Id::new("snippet")).order(egui::Order::Foreground).fixed_pos(rect.min).show(&ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::click());
            let painter = ui.painter().clone();
            painter.rect_filled(r, CornerRadius::same(14), Color32::from_rgb(0x24, 0x24, 0x28));
            painter.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0, Color32::from_rgb(0x44, 0x44, 0x48)), StrokeKind::Inside);
            painter.text(pos2(r.center().x, r.top() + 24.0), Align2::CENTER_CENTER, tr("Code Snippet"), bold(15.0), TEXT);
            if round_icon_button(ui, Rect::from_center_size(pos2(r.right() - 28.0, r.top() + 24.0), vec2(26.0, 26.0)), Id::new("snip-x"), ic::X, 13.0, false, Some(Color32::from_rgb(0x3a, 0x3a, 0x3e)), true).clicked() {
                close = true;
            }
            let inner = r.shrink2(vec2(45.0, 0.0));
            let top = r.top() + 68.0;
            let half = (inner.width() - 12.0) / 2.0;
            let left = Rect::from_min_size(pos2(inner.left(), top), vec2(half, 110.0));
            let right = Rect::from_min_size(pos2(inner.left() + half + 12.0, top), vec2(half, 110.0));
            for c in [left, right] {
                painter.rect_filled(c, CornerRadius::same(12), CARD);
                painter.hline(c.x_range(), c.center().y, Stroke::new(1.0, CARD_SEP));
            }
            let r1 = Rect::from_min_size(left.min, vec2(half, 55.0));
            let r2 = Rect::from_min_size(left.min + vec2(0.0, 55.0), vec2(half, 55.0));
            for (k, (row, label, value)) in [(r1, tr("Language"), tr(snippet::LANGS[self.snippet.lang].name)), (r2, tr("Style"), tr(snippet::THEMES[self.snippet.theme].name))].into_iter().enumerate() {
                painter.text(pos2(row.left() + 14.0, row.center().y), Align2::LEFT_CENTER, label, regular(14.0), TEXT);
                let resp = ui.interact(Rect::from_min_max(pos2(row.center().x - 20.0, row.top() + 6.0), pos2(row.right() - 6.0, row.bottom() - 6.0)), Id::new(("snip-dd", k)), Sense::click());
                if resp.hovered() {
                    painter.rect_filled(resp.rect, CornerRadius::same(8), Color32::from_white_alpha(12));
                }
                painter.text(pos2(row.right() - 40.0, row.center().y), Align2::RIGHT_CENTER, value, bold(14.0), TEXT);
                icon(ui, pos2(row.right() - 22.0, row.center().y), ic::CARET_DOWN, 15.0, TEXT);
                if resp.clicked() {
                    self.snippet.pop = if self.snippet.pop == Some(k as u8) { None } else { Some(k as u8) };
                }
            }
            let s1 = Rect::from_min_size(right.min, vec2(half, 55.0));
            let s2 = Rect::from_min_size(right.min + vec2(0.0, 55.0), vec2(half, 55.0));
            painter.text(pos2(s1.left() + 14.0, s1.center().y), Align2::LEFT_CENTER, tr("Window Frame"), regular(14.0), TEXT);
            painter.text(pos2(s2.left() + 14.0, s2.center().y), Align2::LEFT_CENTER, tr("Line Numbers"), regular(14.0), TEXT);
            switch(ui, pos2(s1.right() - 14.0, s1.center().y), Id::new("snip-frame"), &mut self.snippet.frame);
            switch(ui, pos2(s2.right() - 14.0, s2.center().y), Id::new("snip-lines"), &mut self.snippet.line_numbers);

            // code card
            let code_r = Rect::from_min_max(pos2(inner.left(), top + 132.0), pos2(inner.right(), r.bottom() - 80.0));
            let th = snippet::THEMES[self.snippet.theme];
            painter.rect_filled(code_r, CornerRadius::same(12), th.bg);
            let mut body = code_r;
            if self.snippet.frame {
                let hdr = Rect::from_min_size(code_r.min, vec2(code_r.width(), 46.0));
                painter.rect_filled(hdr, CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 }, th.header);
                let title_r = Rect::from_center_size(hdr.center(), vec2(220.0, 24.0));
                let mut title_ui = ui.new_child(egui::UiBuilder::new().max_rect(title_r));
                title_ui.add(
                    egui::TextEdit::singleline(&mut self.snippet.title)
                        .id(Id::new("snip-title"))
                        .font(bold(14.0))
                        .text_color(th.title)
                        .horizontal_align(egui::Align::Center)
                        .frame(egui::Frame::NONE)
                        .desired_width(220.0),
                );
                for (i, col) in [rgb(0xff, 0x5f, 0x57), rgb(0xfe, 0xbc, 0x2e), rgb(0x28, 0xc8, 0x40)].iter().enumerate() {
                    painter.circle_filled(pos2(hdr.left() + 20.0 + i as f32 * 18.0, hdr.center().y), 6.0, *col);
                }
                body = Rect::from_min_max(pos2(code_r.left(), hdr.bottom()), code_r.max);
            }
            let lang = self.snippet.lang;
            let show_lines = self.snippet.line_numbers;
            let gutter = if show_lines { 34.0 } else { 0.0 };
            let ed = Rect::from_min_max(pos2(body.left() + 10.0 + gutter, body.top() + 12.0), pos2(body.right() - 10.0, body.bottom() - 8.0));
            let mut code_ui = ui.new_child(egui::UiBuilder::new().max_rect(ed));
            code_ui.set_clip_rect(ed);
            let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
                let mut job = egui::text::LayoutJob::default();
                let lines = snippet::highlight(buf.as_str(), &snippet::LANGS[lang]);
                let n = lines.len();
                for (li, runs) in lines.into_iter().enumerate() {
                    for (t, tok) in runs {
                        job.append(&t, 0.0, egui::TextFormat { font_id: egui::FontId::monospace(13.0), color: th.color(tok), line_height: Some(18.0), ..Default::default() });
                    }
                    if li + 1 < n {
                        job.append("\n", 0.0, egui::TextFormat { font_id: egui::FontId::monospace(13.0), color: th.fg, line_height: Some(18.0), ..Default::default() });
                    }
                }
                ui.painter().layout_job(job)
            };
            let out = egui::ScrollArea::both().id_salt("snip-code").max_height(ed.height()).show(&mut code_ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut self.snippet.code).id(Id::new("snip-code-edit")).frame(egui::Frame::NONE).desired_width(f32::INFINITY).desired_rows(14).code_editor().layouter(&mut layouter))
            });
            if show_lines {
                let n_lines = self.snippet.code.split('\n').count();
                let off = out.state.offset().y;
                let text_r = out.inner.rect;
                let lp = painter.with_clip_rect(Rect::from_min_max(pos2(body.left(), ed.top()), pos2(ed.left(), ed.bottom())));
                for k in 0..n_lines {
                    let y = text_r.top() + off * 0.0 + 2.0 + k as f32 * 18.0 + 9.0;
                    lp.text(pos2(ed.left() - 10.0, y), Align2::RIGHT_CENTER, (k + 1).to_string(), egui::FontId::monospace(13.0), th.line_no);
                }
            }

            let ex = Rect::from_center_size(pos2(r.center().x, r.bottom() - 40.0), vec2(116.0, 44.0));
            if pill_button(ui, ex, Id::new("snip-export"), tr("Export"), None, ACCENT, ACCENT_HOVER, 22.0).clicked() {
                export = true;
            }
            if let Some(k) = self.snippet.pop {
                let anchor = if k == 0 { r1.right_bottom() } else { r2.right_bottom() };
                let items: Vec<&str> = if k == 0 { snippet::LANGS.iter().map(|l| tr(l.name)).collect() } else { snippet::THEMES.iter().map(|t| tr(t.name)).collect() };
                let mut chosen = None;
                let pop_w = menu_width(ui, items.iter().map(|it| (*it, "")), 0.0, 160.0);
                let pr = egui::Area::new(Id::new("snip-pop")).order(egui::Order::Tooltip).fixed_pos(anchor + vec2(-pop_w - 10.0, 2.0)).show(&ctx, |ui| {
                    egui::Frame::new().fill(POPOVER).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                        ui.set_width(pop_w);
                        for (i, it) in items.iter().enumerate() {
                            if menu_item(ui, it, "") {
                                chosen = Some(i);
                            }
                        }
                    });
                });
                if let Some(i) = chosen {
                    if k == 0 {
                        self.snippet.lang = i;
                    } else {
                        self.snippet.theme = i;
                    }
                    self.snippet.pop = None;
                } else if ctx.input(|i| i.pointer.any_pressed()) && ctx.input(|i| i.pointer.interact_pos()).map(|p| !pr.response.rect.contains(p) && !r1.union(r2).contains(p)).unwrap_or(false) {
                    self.snippet.pop = None;
                }
            }
        });
        if close {
            self.snippet.open = false;
        }
        if export {
            let img = snippet::render_snippet(&snippet::SnippetOptions {
                code: &self.snippet.code,
                title: &self.snippet.title,
                lang: self.snippet.lang,
                theme: self.snippet.theme,
                frame: self.snippet.frame,
                line_numbers: self.snippet.line_numbers,
            });
            self.snippet.open = false;
            self.set_image(img, trf("Snippet {}", &[&clock_now()]), tr("Code Snippet").into(), None, true);
            if self.settings.mode == BgMode::None {
                self.settings.mode = BgMode::Gradient;
            }
            self.dirty = true;
        }
    }

    /// The seconds left to a screenshot asked for with a delay, over the whole window, and the
    /// button that calls it off.
    fn countdown_ui(&mut self, ui: &mut Ui, full: Rect) {
        let Some(c) = &self.countdown else { return };
        let left = c.at.saturating_duration_since(std::time::Instant::now()).as_secs_f32().ceil().max(1.0) as u32;
        let ctx = ui.ctx().clone();
        modal_shade(&ctx, "countdown-shade", full, 130);
        let size = vec2((full.width() - 40.0).min(460.0), 250.0);
        let rect = Rect::from_center_size(full.center(), size);
        let mut cancel = false;
        egui::Area::new(Id::new("countdown")).order(egui::Order::Foreground).fixed_pos(rect.min).show(&ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(size, Sense::click());
            let painter = ui.painter().clone();
            painter.rect_filled(r, CornerRadius::same(14), Color32::from_rgb(0x24, 0x24, 0x28));
            painter.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0, Color32::from_rgb(0x44, 0x44, 0x48)), StrokeKind::Inside);
            painter.text(pos2(r.center().x, r.top() + 66.0), Align2::CENTER_CENTER, left.to_string(), bold(80.0), TEXT);
            painter.text(pos2(r.center().x, r.top() + 132.0), Align2::CENTER_CENTER, tr("The screenshot is about to be taken"), bold(16.0), TEXT);
            painter.text(pos2(r.center().x, r.top() + 158.0), Align2::CENTER_CENTER, tr("Switch to the window you need: this one will get out of the way"), regular(13.0), DIM);
            let b = Rect::from_center_size(pos2(r.center().x, r.top() + 208.0), vec2(150.0, 38.0));
            cancel = pill_button(ui, b, Id::new("countdown-cancel"), tr("Cancel"), None, BTN, BTN_HOVER, 19.0).clicked();
        });
        if cancel {
            self.cancel_countdown();
        }
    }

    fn toast_ui(&mut self, ui: &mut Ui, full: Rect) {
        let now = ui.ctx().input(|i| i.time);
        let Some((msg, until)) = &mut self.toast else { return };
        if until.is_nan() {
            *until = now + 2.6;
        }
        if now > *until {
            self.toast = None;
            return;
        }
        let msg = msg.clone();
        let canvas_left = if self.base.is_some() || self.video.open() { full.left() + SIDEBAR_W } else { full.left() };
        let cx = (canvas_left + full.right()) / 2.0;
        let g = ui.painter().layout_no_wrap(msg, bold(14.0), TEXT);
        let w = g.size().x + 76.0;
        // above the time line and the buttons of a recording, when one is open
        let r = Rect::from_center_size(pos2(cx, full.bottom() - 36.0 - self.video.bottom()), vec2(w, 44.0));
        let painter = egui::Area::new(Id::new("toast")).order(egui::Order::Tooltip).fixed_pos(r.min).interactable(false).show(ui.ctx(), |ui| {
            ui.allocate_exact_size(r.size(), Sense::hover());
            ui.painter().clone()
        }).inner;
        painter.rect_filled(r, CornerRadius::same(22), Color32::from_rgb(0x4a, 0x4a, 0x4e));
        painter.galley(pos2(r.left() + 18.0, r.center().y - g.size().y / 2.0), g, TEXT);
        painter.text(pos2(r.right() - 24.0, r.center().y), Align2::CENTER_CENTER, ic::X, icon_font(14.0), TEXT);
        let xr = Rect::from_center_size(pos2(r.right() - 24.0, r.center().y), vec2(28.0, 28.0));
        if ui.ctx().input(|i| i.pointer.any_click() && i.pointer.interact_pos().map(|p| xr.contains(p)).unwrap_or(false)) {
            self.toast = None;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    }
}

/// A dark full-window layer under a dialog that also swallows clicks behind it.
fn modal_shade(ctx: &egui::Context, id: &str, full: Rect, alpha: u8) {
    egui::Area::new(Id::new(id)).order(egui::Order::Middle).fixed_pos(full.min).show(ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(full.size(), Sense::click_and_drag());
        ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(alpha));
    });
}

fn menu_item_icon(ui: &mut Ui, glyph: &str, label: &str, key: &str) -> bool {
    menu_item_icon_enabled(ui, glyph, label, key, true)
}

fn menu_item_icon_enabled(ui: &mut Ui, glyph: &str, label: &str, key: &str, enabled: bool) -> bool {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(6), Color32::from_white_alpha(14));
    }
    let fg = if enabled { TEXT } else { Color32::from_white_alpha(70) };
    icon(ui, pos2(r.left() + 18.0, r.center().y), glyph, 15.0, fg);
    ui.painter().text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, label, regular(14.0), fg);
    if !key.is_empty() {
        ui.painter().text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, i18n::keys(key), regular(12.5), if enabled { DIM } else { fg });
    }
    enabled && resp.clicked()
}

fn shape_color(s: &Shape) -> Option<Color32> {
    match s {
        Shape::Pen { color, .. } | Shape::Highlight { color, .. } | Shape::Line { color, .. } | Shape::Arrow { color, .. } | Shape::Rect { color, .. } | Shape::Oval { color, .. } | Shape::Text { color, .. } | Shape::Number { color, .. } => Some(*color),
        Shape::Censor { .. } | Shape::Heal { .. } | Shape::Image { .. } => None,
    }
}

/// Whether the pointer is over the widget of `resp` with no button or other control lying on
/// it there. A control that takes clicks only leaves the drags to the widget under it, so
/// egui counts that one as hovered too, and its cursor would show over the button.
/// The pointer of a brush: a circle as large as what it paints, see-through, with a light rim
/// in a dark one so that it shows on any picture.
fn brush_cursor(painter: &egui::Painter, at: Pos2, r: f32) {
    let r = r.max(1.5);
    painter.circle_filled(at, r, Color32::from_white_alpha(28));
    painter.circle_stroke(at, r + 0.5, Stroke::new(1.0, Color32::from_black_alpha(140)));
    painter.circle_stroke(at, r - 0.5, Stroke::new(1.0, Color32::from_white_alpha(170)));
}

fn hovered_alone(ctx: &egui::Context, resp: &egui::Response) -> bool {
    if !resp.hovered() {
        return false;
    }
    let others: Vec<Id> = ctx.interaction_snapshot(|s| s.hovered.iter().copied().filter(|id| *id != resp.id).collect());
    !others.into_iter().any(|id| ctx.read_response(id).is_some_and(|r| r.sense.senses_click() || r.sense.senses_drag()))
}

/// The width a menu needs for its rows of a label and a key, each as `menu_item` draws it:
/// no narrower than `least`. `lead` is the room an icon takes before the label.
fn menu_width<'a>(ui: &Ui, rows: impl Iterator<Item = (&'a str, &'a str)>, lead: f32, least: f32) -> f32 {
    let wide = |text: &str, size: f32| ui.painter().layout_no_wrap(text.to_string(), regular(size), TEXT).size().x;
    rows.map(|(label, key)| lead + 10.0 + wide(label, 14.0) + if key.is_empty() { 10.0 } else { 24.0 + wide(key, 12.5) + 10.0 }).fold(least, f32::max).ceil()
}

fn menu_item(ui: &mut Ui, label: &str, key: &str) -> bool {
    menu_item_enabled(ui, label, key, true)
}

fn menu_item_enabled(ui: &mut Ui, label: &str, key: &str, enabled: bool) -> bool {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(6), Color32::from_white_alpha(14));
    }
    let fg = if enabled { TEXT } else { Color32::from_white_alpha(70) };
    ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, label, regular(14.0), fg);
    if !key.is_empty() {
        ui.painter().text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, i18n::keys(key), regular(12.5), if enabled { DIM } else { fg });
    }
    enabled && resp.clicked()
}

/// The number of the round handle that turns a text, after the eight that change its box.
const TURN: u8 = 8;
/// What a point that bends an arrow is called among the handles, for the pointer it shows.
const BEND: u8 = 9;
/// How far above the top edge of the frame that handle stands, in points of the window.
const TURN_REACH: f32 = 26.0;

/// A point of the window turned about `c` by `angle` degrees, clockwise.
fn on_screen_turned(p: Pos2, c: Pos2, angle: f32) -> Pos2 {
    let q = turned([p.x, p.y], [c.x, c.y], angle);
    pos2(q[0], q[1])
}

/// Where the handle that turns a text stands: above the middle of the top edge of its frame
/// `r`, turned with it.
fn turn_handle(r: Rect, angle: f32) -> Pos2 {
    on_screen_turned(r.center_top() - vec2(0.0, TURN_REACH), r.center(), angle)
}

/// The pointer for the handle `k` of a frame turned by `angle`: the arrow that lies along the
/// way the handle pulls, or a hand for the one that turns.
fn handle_cursor(k: u8, angle: f32) -> egui::CursorIcon {
    // which way each handle pulls on an upright frame, clockwise from "to the right"
    let way = match k {
        0 | 3 => 45.0,
        1 | 2 => 135.0,
        4 | 6 => 90.0,
        5 | 7 => 0.0,
        _ => return egui::CursorIcon::Grab,
    };
    match (((way + angle).rem_euclid(180.0) / 45.0).round() as i32) % 4 {
        0 => egui::CursorIcon::ResizeHorizontal,
        1 => egui::CursorIcon::ResizeNwSe,
        2 => egui::CursorIcon::ResizeVertical,
        _ => egui::CursorIcon::ResizeNeSw,
    }
}

/// The ends of the size slider, and where it stands for the censor until it is moved.
const SIZE_MIN: f32 = 3.0;
const SIZE_MAX: f32 = 25.0;
const CENSOR_SIZE: f32 = 6.0;

/// The keys that shape the crop frame while it is pulled: Shift for a square, Alt for a frame
/// that keeps its middle. Read anew each frame, so that they can be pressed and let go with
/// the button held.
fn crop_keys(ctx: &egui::Context) -> CropKeys {
    ctx.input(|i| CropKeys { square: i.modifiers.shift, centred: i.modifiers.alt })
}

/// The tool whose options a shape has under the tools when it is selected: every drawn
/// object has them, a picture laid on the sheet has none.
fn options_tool(s: &Shape) -> Option<Tool> {
    match s {
        Shape::Pen { .. } => Some(Tool::Pen),
        Shape::Highlight { .. } => Some(Tool::Highlighter),
        Shape::Line { .. } => Some(Tool::Line),
        Shape::Arrow { .. } => Some(Tool::Arrow),
        Shape::Text { .. } => Some(Tool::Text),
        Shape::Rect { .. } => Some(Tool::Rect),
        Shape::Oval { .. } => Some(Tool::Oval),
        Shape::Censor { .. } => Some(Tool::Censor),
        Shape::Number { .. } => Some(Tool::Number),
        Shape::Heal { .. } => Some(Tool::Heal),
        Shape::Image { .. } => None,
    }
}

/// How thick a stroke of the pen, a line or an arrow is with the slider at `size`, and back.
fn stroke_width(size: f32, px: f32) -> f32 {
    size * 0.75 * px
}

fn stroke_size(width: f32, px: f32) -> f32 {
    (width / (0.75 * px)).clamp(SIZE_MIN, SIZE_MAX)
}

/// How wide a stroke of the highlighter is with the slider at `size`, and back.
fn highlight_width(size: f32, px: f32) -> f32 {
    size * 1.6 * px
}

fn highlight_size(width: f32, px: f32) -> f32 {
    (width / (1.6 * px)).clamp(SIZE_MIN, SIZE_MAX)
}

/// The smallest and the largest letters the slider and the buttons by a text set, in points
/// of the window.
const TEXT_MIN: f32 = 8.0;
const TEXT_MAX: f32 = 72.0;

/// How large the letters of a text are with the slider at `size`, in whole points of the
/// window, and where the slider stands for letters of `points`.
fn text_points(size: f32) -> f32 {
    (TEXT_MIN + (size - SIZE_MIN) / (SIZE_MAX - SIZE_MIN) * (TEXT_MAX - TEXT_MIN)).round().clamp(TEXT_MIN, TEXT_MAX)
}

fn text_slider(points: f32) -> f32 {
    (SIZE_MIN + (points - TEXT_MIN) / (TEXT_MAX - TEXT_MIN) * (SIZE_MAX - SIZE_MIN)).clamp(SIZE_MIN, SIZE_MAX)
}

/// How thick the line of a rectangle or an oval is with the slider at `size`, and back.
fn outline_width(size: f32, px: f32) -> f32 {
    size * 0.6 * px
}

fn outline_size(width: f32, px: f32) -> f32 {
    (width / (0.6 * px)).clamp(SIZE_MIN, SIZE_MAX)
}

/// How large a numbered marker is with the slider at `size`, and back.
fn marker_radius(size: f32, px: f32) -> f32 {
    (8.0 + size * 0.75) * px
}

fn marker_size(radius: f32, px: f32) -> f32 {
    ((radius / px - 8.0) / 0.75).clamp(SIZE_MIN, SIZE_MAX)
}

/// What the size slider sets of a shape, if it sets anything of it: the squares of a censor
/// block, the line of a stroke, a line, an arrow, a rectangle or an oval, the radius of a
/// marker, the letters of a text. All of it in the picture's pixels.
fn slider_sets(s: &Shape) -> Option<f32> {
    match s {
        Shape::Censor { block, .. } => Some(*block),
        Shape::Pen { width, .. } | Shape::Highlight { width, .. } | Shape::Heal { width, .. } | Shape::Line { width, .. } | Shape::Arrow { width, .. } | Shape::Rect { width, .. } | Shape::Oval { width, .. } => Some(*width),
        Shape::Number { radius, .. } => Some(*radius),
        Shape::Text { size, .. } => Some(*size),
        Shape::Image { .. } => None,
    }
}

fn set_by_slider(s: &mut Shape, v: f32) {
    match s {
        Shape::Censor { block, .. } => *block = v,
        Shape::Pen { width, .. } | Shape::Highlight { width, .. } | Shape::Heal { width, .. } | Shape::Line { width, .. } | Shape::Arrow { width, .. } | Shape::Rect { width, .. } | Shape::Oval { width, .. } => *width = v,
        Shape::Number { radius, .. } => *radius = v,
        Shape::Text { size, .. } => *size = v,
        Shape::Image { .. } => {}
    }
}

/// Where the slider stands for a shape, and what the shape gets with the slider at `size`.
/// `px` is how many pixels of the picture a point of the window covers.
fn slider_size(s: &Shape, px: f32) -> Option<f32> {
    let v = slider_sets(s)?;
    Some(match s {
        Shape::Censor { .. } => censor_size(v, px),
        Shape::Number { .. } => marker_size(v, px),
        Shape::Pen { .. } | Shape::Line { .. } | Shape::Arrow { .. } => stroke_size(v, px),
        Shape::Highlight { .. } | Shape::Heal { .. } => highlight_size(v, px),
        Shape::Text { .. } => text_slider(v / px),
        _ => outline_size(v, px),
    })
}

fn sized_by_slider(s: &Shape, size: f32, px: f32) -> Option<f32> {
    slider_sets(s)?;
    Some(match s {
        Shape::Censor { .. } => censor_block(size, px),
        Shape::Number { .. } => marker_radius(size, px),
        Shape::Pen { .. } | Shape::Line { .. } | Shape::Arrow { .. } => stroke_width(size, px),
        Shape::Highlight { .. } | Shape::Heal { .. } => highlight_width(size, px),
        Shape::Text { .. } => text_points(size) * px,
        _ => outline_width(size, px),
    })
}

/// What a look of the edges of a cut is called: for the program and for the user.
fn cut_edge_name(edge: CutEdge) -> (&'static str, &'static str) {
    match edge {
        CutEdge::Straight => ("cut-straight", tr("Join the two parts with no trace")),
        CutEdge::Gap => ("cut-gap", tr("Leave straight edges and a gap")),
        CutEdge::Torn => ("cut-torn", tr("Leave torn edges and a gap")),
        CutEdge::Zigzag => ("cut-zigzag", tr("Leave edges cut in teeth and a gap")),
        CutEdge::Wave => ("cut-wave", tr("Leave wavy edges and a gap")),
        CutEdge::Frayed => ("cut-frayed", tr("Leave frayed edges and a gap")),
    }
}

/// The picture of a look on its button: the two edges the cut leaves, drawn with the shape
/// the cut itself gives them. One line when the parts are joined.
fn paint_cut_edge(painter: &egui::Painter, c: Pos2, edge: CutEdge) {
    let stroke = Stroke::new(1.5, TEXT);
    // a torn edge is drawn deeper than the others, or so small it would read as straight
    let (half, amp) = (9.0, if edge == CutEdge::Torn { 5 } else { 3 });
    if edge == CutEdge::Straight {
        painter.hline((c.x - half)..=(c.x + half), c.y, stroke);
        return;
    }
    // a straight gap is as wide as the others are on average
    let gap = match edge {
        CutEdge::Gap => 3.5,
        CutEdge::Torn => 1.0,
        _ => 2.0,
    };
    for lower in [false, true] {
        let pts: Vec<Pos2> = (0..=18)
            .map(|i| {
                // the wave is drawn shorter than it is cut, to show a crest and a trough
                let col = if edge == CutEdge::Wave { i * 2 } else { i };
                let d = edge.depth(col, 11, amp, lower);
                pos2(c.x - half + i as f32, if lower { c.y + gap + d } else { c.y - gap - d })
            })
            .collect();
        painter.add(egui::Shape::line(pts, stroke));
    }
}

fn censor_block(size: f32, px: f32) -> f32 {
    (size * 1.5 * px).max(3.0)
}

/// Where the slider stands for a censor block with squares of `block`.
fn censor_size(block: f32, px: f32) -> f32 {
    (block / (1.5 * px)).clamp(SIZE_MIN, SIZE_MAX)
}

fn shape_ends(s: &Shape) -> Option<(P, P)> {
    match s {
        Shape::Line { a, b, .. } | Shape::Arrow { a, b, .. } | Shape::Rect { a, b, .. } | Shape::Oval { a, b, .. } | Shape::Censor { a, b, .. } => Some((*a, *b)),
        _ => None,
    }
}

fn set_shape_color(s: &mut Shape, c: Color32) {
    match s {
        Shape::Pen { color, .. } | Shape::Line { color, .. } | Shape::Arrow { color, .. } | Shape::Rect { color, .. } | Shape::Oval { color, .. } | Shape::Text { color, .. } | Shape::Number { color, .. } => *color = c,
        Shape::Highlight { color, .. } => *color = hl_color(c),
        Shape::Censor { .. } | Shape::Heal { .. } | Shape::Image { .. } => {}
    }
}

/// The scale, in points for one pixel of the picture, a picture opens at: its real size, one
/// of its pixels on one pixel of the screen, or smaller when that does not fit into `area`.
fn opening_scale(area: Vec2, picture: Vec2, pixels_per_point: f32) -> f32 {
    let fit = (area.x / picture.x).min(area.y / picture.y);
    fit.min(1.0 / pixels_per_point)
}

/// The handle of the frame `r` on the screen that the pointer at `p` catches, if any: a corner
/// or anywhere along a side. A small frame is caught nearer its edge, to leave its middle free.
fn catch_frame(r: Rect, p: Pos2) -> Option<u8> {
    let reach = (r.width().min(r.height()) / 4.0).clamp(3.0, 9.0);
    frame_hit([r.left(), r.top(), r.right(), r.bottom()], [p.x, p.y], reach)
}

/// The pointer that says what dragging a frame from here would do: a handle as numbered by
/// `handle_points`, 8 for the frame itself, anything else for a new frame.
fn frame_cursor(handle: u8) -> egui::CursorIcon {
    match handle {
        0 | 3 => egui::CursorIcon::ResizeNwSe,
        1 | 2 => egui::CursorIcon::ResizeNeSw,
        4 | 6 => egui::CursorIcon::ResizeVertical,
        5 | 7 => egui::CursorIcon::ResizeHorizontal,
        8 => egui::CursorIcon::Move,
        _ => egui::CursorIcon::Crosshair,
    }
}

/// Whether the shape is a picture that covers the whole of the frame `f` as it stands upright.
/// A turn does not change that: the opened picture stays the floor of the sheet, under what
/// is drawn, and is moved only once it is selected, whatever its angle.
fn covers(s: &Shape, f: Frame) -> bool {
    let b = s.frame().0;
    matches!(s, Shape::Image { .. }) && b[0] <= f[0] as f32 + 0.5 && b[1] <= f[1] as f32 + 0.5 && b[2] >= (f[0] + f[2]) as f32 - 0.5 && b[3] >= (f[1] + f[3]) as f32 - 0.5
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let tail: String = s.chars().rev().take(n - 1).collect::<Vec<_>>().into_iter().rev().collect();
        format!("…{tail}")
    }
}

/// `text` with as much cut off its beginning as it takes to fit in `width`: the end of a name
/// is what tells one picture from another.
fn fit_tail(ui: &Ui, text: &str, font: egui::FontId, width: f32) -> String {
    let wide = |t: &str| ui.painter().layout_no_wrap(t.to_string(), font.clone(), TEXT).size().x;
    if wide(text) <= width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    (1..chars.len()).map(|from| format!("…{}", chars[from..].iter().collect::<String>())).find(|t| wide(t) <= width).unwrap_or_default()
}

/// The small picture of a project, whole, in the middle of a dark box.
fn paint_thumb(ui: &Ui, r: Rect, tex: Option<(egui::TextureId, Vec2)>, radius: u8) {
    ui.painter().rect_filled(r, CornerRadius::same(radius), CANVAS);
    let Some((id, size)) = tex.filter(|(_, size)| size.x >= 1.0 && size.y >= 1.0) else {
        return icon(ui, r.center(), ic::IMAGE, (r.height() * 0.45).min(30.0), DIM);
    };
    let k = (r.width() / size.x).min(r.height() / size.y);
    let fit = Rect::from_center_size(r.center(), size * k);
    // rounded as the box is where it reaches the corners of the box
    let round = if fit.width() >= r.width() - 1.0 && fit.height() >= r.height() - 1.0 { radius } else { radius.min(3) };
    ui.painter().add(egui::Shape::Rect(egui::epaint::RectShape::filled(fit, CornerRadius::same(round), Color32::WHITE).with_texture(id, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)))));
}

/// The three rows about the file on the screen: its name, where it lies, with a button that
/// opens the folder, and one thing more that is said of it.
fn file_rows(ui: &mut Ui, name: &str, location: &str, dir: Option<&std::path::Path>, label: &str, value: &str) {
    section_title(ui, tr("Current File"));
    let rows = card_rows(ui, &[57.0, 57.0, 57.0]);
    let small = |ui: &Ui, r: Rect, label: &str, value: &str| {
        ui.painter().text(pos2(r.left() + 14.0, r.top() + 16.0), Align2::LEFT_CENTER, label, regular(11.5), DIM);
        let v = truncate(value, 30);
        ui.painter().text(pos2(r.left() + 14.0, r.top() + 38.0), Align2::LEFT_CENTER, v, regular(14.5), TEXT);
    };
    small(ui, rows[0], tr("Name"), name);
    small(ui, rows[1], tr("Location"), location);
    let fb = Rect::from_center_size(pos2(rows[1].right() - 30.0, rows[1].center().y), vec2(28.0, 28.0));
    let enabled = dir.is_some();
    let resp = ui.interact(fb, Id::new("open-folder"), if enabled { Sense::click() } else { Sense::hover() });
    icon(ui, fb.center(), ic::FOLDER_OPEN, 17.0, if enabled && resp.hovered() { TEXT } else { Color32::from_white_alpha(if enabled { 160 } else { 50 }) });
    if resp.on_hover_text(tr("Open the folder")).clicked() {
        if let Some(d) = dir {
            open_with_system(d);
        }
    }
    small(ui, rows[2], label, value);
}

/// The sign of a recording in the corner of its small picture.
fn film_mark(ui: &Ui, pic: Rect, radius: f32) {
    let c = pos2(pic.left() + radius + 4.0, pic.bottom() - radius - 4.0);
    ui.painter().circle_filled(c, radius, Color32::from_black_alpha(190));
    icon(ui, c, ic::PLAY, radius * 1.1, Color32::WHITE);
}

/// Paint the outside of rounded corners with `bg`, making a rectangle look rounded.
fn cover_corners(ui: &Ui, rect: Rect, r: f32, bg: Color32) {
    let p = ui.painter();
    for (cx, cy, sx, sy) in [
        (rect.left(), rect.top(), 1.0f32, 1.0f32),
        (rect.right(), rect.top(), -1.0, 1.0),
        (rect.left(), rect.bottom(), 1.0, -1.0),
        (rect.right(), rect.bottom(), -1.0, -1.0),
    ] {
        let mut pts = vec![pos2(cx, cy)];
        for i in 0..=10 {
            let a = i as f32 / 10.0 * std::f32::consts::FRAC_PI_2;
            pts.push(pos2(cx + sx * (r - r * a.sin()), cy + sy * (r - r * a.cos())));
        }
        p.add(egui::Shape::convex_polygon(pts, bg, Stroke::NONE));
    }
}

/// `frame` made larger, where it has to be, to take in the box `b` (left, top, right, bottom)
/// whole; as it was if that would be more than a sheet can be.
fn grown_frame(frame: Frame, b: [f32; 4]) -> Frame {
    let [x, y, w, h] = frame;
    let (l, t) = (x.min(b[0].floor() as i32), y.min(b[1].floor() as i32));
    let (r, bottom) = ((x + w).max(b[2].ceil() as i32), (y + h).max(b[3].ceil() as i32));
    if r - l > MAX_SHEET || bottom - t > MAX_SHEET {
        return frame;
    }
    [l, t, r - l, bottom - t]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_opens_maximised_only_when_it_was_maximised_when_closed() {
        assert!(maximized_in(Some("on")));
        assert!(!maximized_in(Some("off")));
        assert!(!maximized_in(None));
        assert!(!maximized_in(Some("")));
    }

    /// The command interpreter of Windows reads `%NAME%` and `&` in what it is given as its
    /// own, so a path handed to it can run a command: nothing in the program starts it.
    #[test]
    fn nothing_is_handed_to_the_command_interpreter() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        // put together here, so that this test does not find itself
        let started = format!("Command::new({}", "\"cmd");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(!text.contains(&started), "{} starts cmd.exe", path.display());
            }
        }
    }

    #[test]
    fn a_colour_is_read_from_its_hex_text() {
        assert_eq!(parse_hex_color("#3584E4"), Some(Color32::from_rgb(0x35, 0x84, 0xe4)));
        assert_eq!(parse_hex_color(" 3584e4 "), Some(Color32::from_rgb(0x35, 0x84, 0xe4)));
        assert_eq!(parse_hex_color("#f0a"), Some(Color32::from_rgb(0xff, 0x00, 0xaa)));
        assert_eq!(parse_hex_color("#3584E"), None);
        assert_eq!(parse_hex_color("#zz84e4"), None);
        assert_eq!(parse_hex_color("#ёё"), None);
    }

    #[test]
    fn the_sheet_grows_to_take_in_a_shape_drawn_beside_it() {
        let f = [0, 0, 800, 600];
        // wholly on the sheet: nothing changes
        assert_eq!(grown_frame(f, [10.0, 10.0, 200.0, 100.0]), f);
        // begun above and to the left of the picture
        assert_eq!(grown_frame(f, [-30.5, -12.2, 100.0, 100.0]), [-31, -13, 831, 613]);
        // past the right and the bottom, on a sheet already cropped
        assert_eq!(grown_frame([50, 40, 300, 200], [100.0, 100.0, 400.2, 260.0]), [50, 40, 351, 220]);
        // never larger than a sheet can be
        assert_eq!(grown_frame(f, [-20000.0, 0.0, 10.0, 10.0]), f);
    }

    #[test]
    fn the_pointer_of_a_handle_lies_the_way_the_handle_pulls() {
        use egui::CursorIcon::*;
        // upright: corners on the diagonals, sides straight
        assert_eq!([0, 1, 2, 3, 4, 5, 6, 7].map(|k| handle_cursor(k, 0.0)), [ResizeNwSe, ResizeNeSw, ResizeNeSw, ResizeNwSe, ResizeVertical, ResizeHorizontal, ResizeVertical, ResizeHorizontal]);
        // turned by a quarter the sides change places, by an eighth they lie on the diagonals
        assert_eq!(handle_cursor(5, 90.0), ResizeVertical);
        assert_eq!(handle_cursor(4, -90.0), ResizeHorizontal);
        assert_eq!(handle_cursor(5, 45.0), ResizeNwSe);
        assert_eq!(handle_cursor(5, -45.0), ResizeNeSw);
        assert_eq!(handle_cursor(3, 45.0), ResizeVertical);
        assert_eq!(handle_cursor(5, 180.0), ResizeHorizontal);
        assert_eq!(handle_cursor(5, 170.0), ResizeHorizontal);
        assert_eq!(handle_cursor(TURN, 30.0), Grab);
        // the handle that turns stands above the top edge and goes round with the frame
        let r = Rect::from_min_max(pos2(100.0, 100.0), pos2(300.0, 200.0));
        assert_eq!(turn_handle(r, 0.0), pos2(200.0, 100.0 - TURN_REACH));
        let right = turn_handle(r, 90.0);
        assert!((right - pos2(200.0 + 50.0 + TURN_REACH, 150.0)).length() < 0.01, "{right:?}");
    }

    #[test]
    fn the_slider_sets_how_large_the_squares_of_a_censor_block_are() {
        // where the slider stands at first gives the squares the tool always had
        assert_eq!(censor_block(CENSOR_SIZE, 1.0), 9.0);
        assert_eq!(censor_block(CENSOR_SIZE, 2.0), 18.0);
        assert!(censor_block(SIZE_MAX, 1.0) > censor_block(CENSOR_SIZE, 1.0) * 4.0);
        assert!(censor_block(SIZE_MIN, 1.0) < censor_block(CENSOR_SIZE, 1.0));
        // squares never get too small to hide anything
        assert_eq!(censor_block(SIZE_MIN, 0.1), 3.0);
        // the slider shows the block it is about to change
        for size in [SIZE_MIN, 4.5, CENSOR_SIZE, 17.0, SIZE_MAX] {
            assert!((censor_size(censor_block(size, 1.6), 1.6) - size).abs() < 0.001);
        }
        // a block drawn at another zoom may lie past the ends of the slider
        assert_eq!(censor_size(400.0, 1.0), SIZE_MAX);
        assert_eq!(censor_size(1.0, 1.0), SIZE_MIN);
    }

    #[test]
    fn the_slider_shows_and_sets_what_a_selected_shape_has() {
        let red = Color32::RED;
        let rect = Shape::Rect { a: [0.0, 0.0], b: [50.0, 50.0], color: red, width: 6.0, fill: Color32::TRANSPARENT, angle: 45.0 };
        let oval = Shape::Oval { a: [0.0, 0.0], b: [50.0, 50.0], color: red, width: 4.0, fill: Color32::TRANSPARENT, angle: 0.0 };
        let marker = Shape::Number { pos: [10.0, 10.0], radius: 22.0, color: red, fill: Color32::WHITE, border: Color32::TRANSPARENT };
        let block = Shape::Censor { a: [0.0, 0.0], b: [50.0, 50.0], block: 18.0, angle: 0.0 };
        // what the tools draw with is what the slider is worked back from
        assert_eq!(outline_width(4.0, 1.0), 2.4);
        assert_eq!(marker_radius(9.0, 1.0), 14.75);
        for px in [1.0, 1.6, 2.0] {
            for shape in [&rect, &oval, &marker, &block] {
                // setting a shape to what the slider shows for it leaves it as it is
                let shown = slider_size(shape, px).unwrap();
                let same = sized_by_slider(shape, shown, px).unwrap();
                assert!((same - slider_sets(shape).unwrap()).abs() < 0.001, "{shape:?} at {px}");
                // and further along the slider it gets more of it
                assert!(sized_by_slider(shape, SIZE_MAX, px).unwrap() > sized_by_slider(shape, SIZE_MIN, px).unwrap());
            }
        }
        let mut wide = rect.clone();
        set_by_slider(&mut wide, outline_width(SIZE_MAX, 1.0));
        assert!(matches!(wide, Shape::Rect { width, angle, .. } if (width - 15.0).abs() < 0.001 && angle == 45.0));
        // a line thinner than the slider goes, or a marker smaller, stands at its end
        assert_eq!(outline_size(0.5, 1.0), SIZE_MIN);
        assert_eq!(marker_size(9.0, 1.0), SIZE_MIN);
        // the slider sets nothing of a picture laid on the sheet, and it has no options
        let pic = Arc::new(Picture::new(RgbaImage::new(4, 4)));
        let picture = Shape::Image { a: [0.0, 0.0], b: [4.0, 4.0], pic, src: [0.0, 0.0, 4.0, 4.0], angle: 0.0 };
        assert!(slider_size(&picture, 1.0).is_none() && sized_by_slider(&picture, 5.0, 1.0).is_none());
        assert_eq!(options_tool(&picture), None);
        // every drawn object has the options of its own tool under the tools when selected
        assert_eq!(options_tool(&rect), Some(Tool::Rect));
        assert_eq!(options_tool(&marker), Some(Tool::Number));
        assert_eq!(options_tool(&block), Some(Tool::Censor));
    }

    #[test]
    fn the_slider_sets_the_line_of_a_stroke_and_the_letters_of_a_text() {
        let red = Color32::RED;
        let pen = Shape::Pen { pts: vec![[0.0, 0.0], [5.0, 5.0]], color: red, width: 6.0 };
        let marked = Shape::Highlight { pts: vec![[0.0, 0.0], [5.0, 5.0]], color: hl_color(red), width: 20.0 };
        let line = Shape::Line { a: [0.0, 0.0], b: [9.0, 9.0], color: red, width: 6.0 };
        let arrow = Shape::Arrow { a: [0.0, 0.0], b: [9.0, 9.0], color: red, width: 9.0, bend: vec![] };
        let text = Shape::Text { pos: [0.0, 0.0], text: "a".into(), color: red, size: 32.0, fill: Color32::TRANSPARENT, outline: Color32::TRANSPARENT, font: FontChoice::Sans, area: [0.0, 0.0], angle: 0.0 };
        for (shape, tool) in [(&pen, Tool::Pen), (&marked, Tool::Highlighter), (&line, Tool::Line), (&arrow, Tool::Arrow), (&text, Tool::Text)] {
            assert_eq!(options_tool(shape), Some(tool));
            for px in [1.0, 1.6, 2.0] {
                // setting a shape to what the slider shows for it leaves it as it is
                let shown = slider_size(shape, px).unwrap();
                let same = sized_by_slider(shape, shown, px).unwrap();
                assert!((same - slider_sets(shape).unwrap()).abs() < 0.001, "{shape:?} at {px}: {same}");
                assert!(sized_by_slider(shape, SIZE_MAX, px).unwrap() > sized_by_slider(shape, SIZE_MIN, px).unwrap());
            }
        }
        // a line thinner than the slider goes stands at its end
        assert_eq!(stroke_size(1.0, 2.0), SIZE_MIN);
        // what the tools draw with is what the slider is worked back from
        assert_eq!(stroke_width(5.0, 1.0), 3.75);
        assert_eq!(stroke_size(3.75, 1.0), 5.0);
        assert_eq!(highlight_size(highlight_width(16.0, 2.0), 2.0), 16.0);
        // the letters go from the smallest to the largest the buttons by a text allow, in
        // whole points, and the size a text starts with is on the slider
        assert_eq!((text_points(SIZE_MIN), text_points(SIZE_MAX)), (TEXT_MIN, TEXT_MAX));
        assert_eq!(text_points(text_slider(22.0)), 22.0);
        for points in 8..=72 {
            assert_eq!(text_points(text_slider(points as f32)), points as f32);
        }
        let mut larger = text.clone();
        set_by_slider(&mut larger, sized_by_slider(&text, SIZE_MAX, 2.0).unwrap());
        assert!(matches!(larger, Shape::Text { size, .. } if size == 144.0));
        // a text pulled larger than the slider goes stands at its end
        assert_eq!(slider_size(&Shape::Text { pos: [0.0, 0.0], text: "a".into(), color: red, size: 300.0, fill: Color32::TRANSPARENT, outline: Color32::TRANSPARENT, font: FontChoice::Sans, area: [0.0, 0.0], angle: 0.0 }, 1.0), Some(SIZE_MAX));
    }

    #[test]
    fn a_copied_object_lands_beside_the_first_or_in_the_middle_of_what_is_shown() {
        let arrow = Shape::Arrow { a: [100.0, 100.0], b: [200.0, 160.0], color: Color32::RED, width: 4.0, bend: vec![] };
        let sheet = [0, 0, 800, 600];
        // each paste a step further from where the object was copied
        let Shape::Arrow { a, b, .. } = place_copy(arrow.clone(), 1, 20.0, sheet) else { panic!() };
        assert_eq!((a, b), ([120.0, 120.0], [220.0, 180.0]));
        let Shape::Arrow { a, .. } = place_copy(arrow.clone(), 3, 20.0, sheet) else { panic!() };
        assert_eq!(a, [160.0, 160.0]);
        // on a sheet that has no such place, or cropped to leave it out, in the middle
        let Shape::Arrow { a, b, .. } = place_copy(arrow.clone(), 1, 20.0, [1000, 1000, 400, 200]) else { panic!() };
        assert_eq!(([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]), [1200.0, 1100.0]);
        assert_eq!((b[0] - a[0], b[1] - a[1]), (100.0, 60.0), "the object keeps its size");
        let small = place_copy(arrow, 40, 20.0, sheet);
        let m = small.bounds();
        assert_eq!([(m[0] + m[2]) / 2.0, (m[1] + m[3]) / 2.0], [400.0, 300.0], "a copy stepped off the sheet comes back to its middle");
    }

    #[test]
    fn a_picture_that_fits_opens_at_its_real_size() {
        assert_eq!(opening_scale(vec2(1000.0, 700.0), vec2(750.0, 444.0), 1.0), 1.0);
        // the same room on a screen of double density: one pixel of the picture is half a point
        assert_eq!(opening_scale(vec2(1000.0, 700.0), vec2(750.0, 444.0), 2.0), 0.5);
    }

    #[test]
    fn a_picture_that_does_not_fit_is_made_smaller_until_it_does() {
        // too wide
        assert_eq!(opening_scale(vec2(1000.0, 700.0), vec2(2000.0, 700.0), 1.0), 0.5);
        // too tall
        assert_eq!(opening_scale(vec2(1000.0, 700.0), vec2(500.0, 2800.0), 1.0), 0.25);
        // on a dense screen it fits at its real size only while it has the pixels for it
        assert_eq!(opening_scale(vec2(1000.0, 700.0), vec2(4000.0, 1000.0), 2.0), 0.25);
    }
}

/// The picture of a healing stroke along `line` on the screen, `width` points wide: one round
/// brush, see-through and with a darker rim, whose overlaps do not add up. Made at `ppp`
/// pixels for a point, with the place on the screen it goes to.
/// A piece of a stroke of the pen or the highlighter, on the screen: its points, how wide it
/// is, its colour, and whether its ends are square (the highlighter's) rather than round.
type StrokePiece = (Vec<Pos2>, f32, Color32, bool);

/// A stroke of the pen or the highlighter while it is drawn, made as the picture will have it
/// once it is let go: the same smoothed path, the same joins and ends.
fn stroke_preview(pieces: &[StrokePiece], ppp: f32) -> Option<(egui::ColorImage, Rect)> {
    use tiny_skia as sk;
    let pieces: Vec<&StrokePiece> = pieces.iter().filter(|p| !p.0.is_empty()).collect();
    // a square end reaches out half the width, and further at a slant
    let r = pieces.iter().map(|(l, w, _, square)| Rect::from_points(l).expand(w * if *square { 0.75 } else { 0.5 } + 2.0)).reduce(|a, b| a.union(b))?;
    let (pw, ph) = ((r.width() * ppp).ceil() as u32, (r.height() * ppp).ceil() as u32);
    if pw == 0 || ph == 0 || pw > 8192 || ph > 8192 {
        return None;
    }
    let mut pm = sk::Pixmap::new(pw, ph)?;
    let t = sk::Transform::from_row(ppp, 0.0, 0.0, ppp, -r.min.x * ppp, -r.min.y * ppp);
    for (line, width, color, square) in pieces {
        let pts: Vec<[f32; 2]> = line.iter().map(|p| [p.x, p.y]).collect();
        let Some(path) = crate::render::smooth_path(&pts) else { continue };
        let cap = if *square { sk::LineCap::Square } else { sk::LineCap::Round };
        let st = sk::Stroke { width: width.max(0.5), line_cap: cap, line_join: sk::LineJoin::Round, ..Default::default() };
        pm.stroke_path(&path, &crate::render::paint_of(*color), &st, t, None);
    }
    let img = egui::ColorImage::from_rgba_premultiplied([pw as usize, ph as usize], pm.data());
    Some((img, Rect::from_min_size(r.min, vec2(pw as f32 / ppp, ph as f32 / ppp))))
}

fn heal_preview(lines: &[(Vec<Pos2>, f32)], ppp: f32) -> Option<(egui::ColorImage, Rect)> {
    use tiny_skia as sk;
    let lines: Vec<(&[Pos2], f32)> = lines.iter().filter(|(l, _)| !l.is_empty()).map(|(l, w)| (l.as_slice(), w.max(1.0))).collect();
    let r = lines.iter().map(|(l, w)| Rect::from_points(l).expand(w / 2.0 + 2.0)).reduce(|a, b| a.union(b))?;
    let (pw, ph) = ((r.width() * ppp).ceil() as u32, (r.height() * ppp).ceil() as u32);
    if pw == 0 || ph == 0 || pw > 8192 || ph > 8192 {
        return None;
    }
    let mut pm = sk::Pixmap::new(pw, ph)?;
    let path = |line: &[Pos2]| {
        let mut pb = sk::PathBuilder::new();
        let first = line.first()?;
        pb.move_to(first.x, first.y);
        if line.len() == 1 {
            pb.line_to(first.x + 0.01, first.y);
        }
        for p in &line[1..] {
            pb.line_to(p.x, p.y);
        }
        pb.finish()
    };
    let t = sk::Transform::from_row(ppp, 0.0, 0.0, ppp, -r.min.x * ppp, -r.min.y * ppp);
    let stroke = |w: f32| sk::Stroke { width: w, line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
    let mut paint = sk::Paint::default();
    // the rims of all the pieces, then the insides laid in place of them, not over them, so
    // that the pieces show as one stroke
    paint.set_color_rgba8(40, 40, 40, 150);
    paint.blend_mode = sk::BlendMode::Source;
    for (line, width) in &lines {
        if let Some(p) = path(line) {
            pm.stroke_path(&p, &paint, &stroke(*width), t, None);
        }
    }
    paint.set_color_rgba8(255, 255, 255, 100);
    for (line, width) in &lines {
        if let Some(p) = path(line) {
            pm.stroke_path(&p, &paint, &stroke((width - 3.0).max(0.5)), t, None);
        }
    }
    let img = egui::ColorImage::from_rgba_premultiplied([pw as usize, ph as usize], pm.data());
    Some((img, Rect::from_min_size(r.min, vec2(pw as f32 / ppp, ph as f32 / ppp))))
}
