//! Watching a recording where the program cannot play one yet: nothing is opened and nothing
//! is shown. It stands in for `video_view`, with the same names.

use crate::render::Shape;
use egui::{Rect, Ui};
use std::path::Path;

/// Whether this system's version of the program plays recordings.
pub const AVAILABLE: bool = false;

#[derive(Default)]
pub struct State;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Export {
    Frame,
    Gif([usize; 2]),
    Copy([usize; 2]),
}

/// A pace in words.
pub fn times(rate: u32) -> String {
    format!("{}×", rate as f32 / 100.0)
}

pub fn first_picture(_path: &Path) -> Option<image::RgbaImage> {
    None
}

pub enum Event {
    Toast(String),
    NeedsCodec,
    ExportMenu,
    SpeedMenu(egui::Pos2),
    PointerMenu(egui::Pos2),
    SoundMenu(egui::Pos2),
    Crop,
    SaveAs { name: String, dir: Option<std::path::PathBuf>, export: Option<Export> },
    Picture { image: image::RgbaImage, name: String, from: String },
}

impl State {
    pub fn open(&self) -> bool {
        false
    }

    pub fn busy(&self) -> bool {
        false
    }

    pub fn bottom(&self) -> f32 {
        0.0
    }

    pub fn top(&self) -> f32 {
        0.0
    }

    pub fn locked(&self) -> bool {
        false
    }

    pub fn serial(&self) -> u64 {
        0
    }

    pub fn size(&self) -> Option<[u32; 2]> {
        None
    }

    pub fn about(&self) -> Option<(&Path, String, u64)> {
        None
    }

    pub fn leaving(&self) -> bool {
        false
    }

    pub fn pause(&self) {}

    pub fn colour_at(&self, _across: f32, _down: f32) -> Option<egui::Color32> {
        None
    }

    pub fn exchange(&mut self, _steps: Vec<Vec<Shape>>, _shapes: &mut Vec<Shape>, _selected: &mut Option<usize>, _changed: bool) -> bool {
        false
    }

    pub fn picture(&mut self, _painter: &egui::Painter, _rect: Rect, _ppp: f32) {}

    pub fn large(&self) -> Option<([f32; 4], [f32; 4])> {
        None
    }

    pub fn veils(&self, _painter: &egui::Painter, _shapes: &[Shape], _to_screen: &dyn Fn([f32; 2]) -> egui::Pos2) {}

    pub fn show(&mut self, _ctx: &egui::Context, _path: &Path) -> Option<Event> {
        None
    }

    pub fn close(&mut self) {}

    pub fn poll(&mut self, _ctx: &egui::Context, _asking: bool) -> Option<Event> {
        None
    }

    pub fn show_as(&mut self, _what: &str) {}

    pub fn crop(&mut self, _frame: &mut Option<[i32; 4]>) -> bool {
        false
    }

    pub fn framing(&mut self, _on: bool) {}

    pub fn under(&mut self, _on: bool) {}

    pub fn ask_save(&mut self) -> Option<Event> {
        None
    }

    pub fn cancel_saving(&mut self) {}

    pub fn speed(&self) -> Option<u32> {
        None
    }

    pub fn speeds(&self) -> &'static [u32] {
        &[]
    }

    pub fn set_speed(&mut self, _rate: u32) {}

    pub fn pointer(&self) -> Option<(bool, u32)> {
        None
    }

    pub fn zooms(&self) -> &'static [u32] {
        &[]
    }

    pub fn set_pointer(&mut self, _light: bool, _zoom: u32) {}

    pub fn sound(&self) -> Option<(bool, bool)> {
        None
    }

    pub fn set_muted(&mut self, _muted: bool) {}

    pub fn split_sound(&mut self) {}

    pub fn set_sound_off(&mut self, _off: bool) {}

    pub fn set_home(&mut self, _dir: Option<std::path::PathBuf>) {}

    pub fn dubbing(&self) -> Option<(bool, bool)> {
        None
    }

    pub fn voiced(&self) -> bool {
        false
    }

    pub fn dub(&mut self) -> Option<Event> {
        None
    }

    pub fn undub(&mut self) {}

    pub fn open_outside(&self, _folder: bool) -> Option<Event> {
        None
    }

    pub fn export_sizes(&self) -> Vec<[usize; 2]> {
        Vec::new()
    }

    pub fn export(&mut self, _what: Export) -> Option<Event> {
        None
    }

    pub fn path(&self) -> Option<&Path> {
        None
    }

    pub fn kept(&mut self) -> Option<String> {
        None
    }

    pub fn parting(&mut self) -> Option<(u64, String)> {
        None
    }

    pub fn restore(&mut self, _manifest: &str) -> bool {
        false
    }

    pub fn small(&self) -> Option<image::RgbaImage> {
        None
    }

    pub fn save_to(&mut self, _ctx: &egui::Context, _to: std::path::PathBuf, _export: Option<Export>) -> Option<Event> {
        None
    }

    pub fn ui(&mut self, _ui: &mut Ui, _full: Rect, _side: f32) -> Option<Event> {
        None
    }
}
