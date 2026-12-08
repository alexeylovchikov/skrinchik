//! Recording the screen where the program cannot do it yet: nothing is offered and nothing
//! happens. It stands in for `record_view`, with the same names.

use egui::{Rect, Ui};

/// Whether this system's version of the program records the screen.
pub const AVAILABLE: bool = false;

#[derive(Default)]
pub struct State;

pub enum Event {
    Toast(String),
    Play(std::path::PathBuf),
    Made(std::path::PathBuf),
    StepAside,
    ComeBack,
}

/// The folder what is made of a recording is offered to be saved in.
pub fn videos_dir() -> Option<std::path::PathBuf> {
    None
}

impl State {
    pub fn open(&self) -> bool {
        false
    }

    pub fn busy(&self) -> bool {
        false
    }

    pub fn start(&mut self, _ctx: &egui::Context, _name: &str, _dir: Option<&std::path::Path>) -> Option<Event> {
        None
    }

    pub fn ask_for_codec(&mut self) {}

    pub fn show_license(&mut self) {}

    pub fn finish_now(&mut self) {}

    pub fn poll(&mut self, _ctx: &egui::Context) -> Vec<Event> {
        Vec::new()
    }

    pub fn show_as(&mut self, _what: &str) {}

    pub fn ui(&mut self, _ui: &mut Ui, _full: Rect) -> Option<Event> {
        None
    }
}
