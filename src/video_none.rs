//! Watching a recording where the program cannot play one yet: nothing is opened and nothing
//! is shown. It stands in for `video_view`, with the same names.

use crate::render::Shape;
use egui::{Rect, Ui};
use std::path::Path;

/// Whether this system's version of the program plays recordings.
pub const AVAILABLE: bool = false;

#[derive(Default)]
pub struct State;

pub enum Event {
    Toast(String),
    NeedsCodec,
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

    pub fn show(&mut self, _ctx: &egui::Context, _path: &Path) -> Option<Event> {
        None
    }

    pub fn close(&mut self) {}

    pub fn poll(&mut self, _ctx: &egui::Context, _asking: bool) -> Option<Event> {
        None
    }

    pub fn show_as(&mut self, _what: &str) {}

    pub fn ui(&mut self, _ui: &mut Ui, _full: Rect, _side: f32) -> Option<Event> {
        None
    }
}
