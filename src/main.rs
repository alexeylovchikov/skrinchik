#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod background;
mod capture;
mod catalog;
mod changelog;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod codec;
mod cover;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod export;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod cuts;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod follow;
mod heal;
mod history;
mod i18n;
mod i18n_text;
mod instance;
mod json;
mod models;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod movie;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod notes;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod mp4;
mod ocr;
#[cfg(target_os = "macos")]
mod open_with;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod overlay;
mod veil;
mod picker;
#[cfg(target_os = "linux")]
mod pipewire;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod player;
mod preferences;
#[cfg(target_os = "linux")]
mod raise;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod record;
// the window of a recording; where the screen cannot be recorded yet, its stand-in
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
#[path = "record_none.rs"]
mod record_view;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod record_view;
mod render;
mod sample;
#[cfg(target_os = "macos")]
mod shortcut;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod screen;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod sound;
mod snippet;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod stretch;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod trim;
mod update;
mod update_view;
// the window a recording is watched in; where recordings cannot be played yet, its stand-in
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
#[path = "video_none.rs"]
mod video_view;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod video_view;
mod widgets;
#[cfg(windows)]
mod wincap;
#[cfg(target_os = "macos")]
mod maccap;
#[cfg(target_os = "macos")]
mod macsound;
// the screens and windows there are to record, where the program itself asks which
#[cfg(target_os = "macos")]
use maccap as system_screens;
#[cfg(windows)]
use wincap as system_screens;
#[cfg(target_os = "linux")]
mod linsound;
#[cfg(windows)]
mod winsound;
// the sound of the system, read for a recording and played back to it
#[cfg(target_os = "linux")]
use linsound as system_sound;
#[cfg(target_os = "macos")]
use macsound as system_sound;
#[cfg(windows)]
use winsound as system_sound;

use std::sync::Arc;

pub const APP_NAME: &str = "Skrinchik";
/// Wayland app id and X11 window class: a desktop entry with this name gives the window its icon.
pub const APP_ID: &str = "skrinchik";

/// The window's Wayland app id and X11 class. Inside a Flatpak the desktop entry is named
/// after the application (`$FLATPAK_ID`), so the window takes that name to get its icon.
fn window_app_id() -> String {
    std::env::var("FLATPAK_ID").ok().filter(|id| !id.is_empty()).unwrap_or_else(|| APP_ID.to_string())
}

/// The window icon, rendered from `assets/icon/skrinchik.svg`.
pub static ICON_PNG: &[u8] = include_bytes!("../assets/icon/skrinchik-256.png");

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), Arc::new(egui::FontData::from_static(render::font_regular_bytes())));
    fonts.font_data.insert("inter-bold".into(), Arc::new(egui::FontData::from_static(render::font_bold_bytes())));
    fonts.font_data.insert("inter-semibold".into(), Arc::new(egui::FontData::from_static(render::font_semibold_bytes())));
    fonts.font_data.insert("mono".into(), Arc::new(egui::FontData::from_static(render::font_mono_bytes())));
    let mut ph = egui::FontData::from_static(egui_phosphor::Variant::Regular.font_bytes());
    ph.tweak.y_offset_factor = 0.0;
    fonts.font_data.insert("phosphor".into(), Arc::new(ph));

    let prop = fonts.families.entry(egui::FontFamily::Proportional).or_default();
    prop.insert(0, "inter".into());
    prop.push("phosphor".into());
    let mono = fonts.families.entry(egui::FontFamily::Monospace).or_default();
    mono.insert(0, "mono".into());
    mono.push("phosphor".into());
    fonts.families.insert(egui::FontFamily::Name("bold".into()), vec!["inter-bold".into(), "inter".into(), "phosphor".into()]);
    fonts.families.insert(egui::FontFamily::Name("semibold".into()), vec!["inter-semibold".into(), "inter".into(), "phosphor".into()]);
    fonts.families.insert(egui::FontFamily::Name("icons".into()), vec!["phosphor".into(), "inter".into()]);
    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result<()> {
    i18n::init();
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot: Option<std::path::PathBuf> = None;
    let mut open_path: Option<std::path::PathBuf> = None;
    // started for one screenshot: the window stays hidden until the picker covers the screen
    let mut capture = false;
    let mut region = None;
    let mut new_window = false;
    // from the tray: a screenshot after a delay, or a recording of the screen
    let mut delay = None;
    let mut record = false;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--background" {
            background::run();
            return Ok(());
        }
        if args[i] == "--capture" {
            capture = true;
        }
        // the area of the last screenshot, from the background process: the picker starts with it
        if args[i] == "--region" && i + 1 < args.len() {
            region = picker::parse_region(&args[i + 1]);
            if let Some(area) = region {
                picker::remember(area);
            }
            i += 2;
            continue;
        }
        if args[i] == "--delay" && i + 1 < args.len() {
            delay = instance::parse_delay(&args[i + 1]);
            i += 2;
            continue;
        }
        if args[i] == "--record" {
            record = true;
        }
        if args[i] == "--screenshot" && i + 1 < args.len() {
            screenshot = Some(args[i + 1].clone().into());
            i += 2;
            continue;
        }
        if args[i] == instance::NEW_WINDOW {
            new_window = true;
        }
        if !args[i].starts_with("--") {
            open_path = Some(args[i].clone().into());
        }
        i += 1;
    }

    // what a window of its own starts with: the window is shown meanwhile, not hidden as for
    // a screenshot taken at once
    let then = if record {
        Some(instance::Ask::Record)
    } else {
        delay.map(instance::Ask::Delayed)
    };
    if then.is_some() {
        capture = false;
    }

    // a window is open already: it takes the screenshot or the file, and this program ends
    if screenshot.is_none() && !new_window && instance::wanted() {
        let ask = if let Some(then) = &then {
            then.clone()
        } else if capture {
            instance::Ask::Capture(region)
        } else if let Some(path) = &open_path {
            instance::Ask::Open(instance::whole(path))
        } else {
            instance::Ask::Show
        };
        if instance::hand_over(&ask) {
            return Ok(());
        }
    }

    let size = if screenshot.is_some() { [930.0, 700.0] } else { [1060.0, 760.0] };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_app_id(window_app_id())
        .with_inner_size(size)
        .with_min_inner_size([720.0, 520.0])
        .with_decorations(false)
        .with_resizable(true);
    // macOS draws the frame itself: its three buttons, the round corners and the shadow, with
    // the title bar clear over the program's own header (`cover::dress` puts the buttons there)
    if cfg!(target_os = "macos") {
        viewport = viewport.with_decorations(true).with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    }
    if cfg!(target_os = "macos") {
        // the Dock shows the icon of the application, with the margin the others have; an
        // empty one here leaves it alone, and none would be the library's own
        viewport = viewport.with_icon(egui::IconData::default());
    } else if let Ok(icon) = eframe::icon_data::from_png_bytes(ICON_PNG) {
        viewport = viewport.with_icon(icon);
    }
    // On Wayland the window can't be hidden, so it is made see-through during a capture.
    if app::is_wayland() {
        viewport = viewport.with_transparent(true);
    }
    if capture {
        viewport = viewport.with_visible(false);
    }
    // maximised as it was when the program last closed; a window started for one screenshot
    // is maximised only once it is shown (`App::maximize_when_shown`)
    if screenshot.is_none() && !capture && app::starts_maximized() {
        viewport = viewport.with_maximized(true);
    }
    // on macOS once the program has launched: the background process is the same program to
    // the system, and started before that it can lose the file the window was opened with
    let starts_background = screenshot.is_none() && !capture;
    if starts_background && !cfg!(target_os = "macos") {
        background::on_window_start();
    }
    if screenshot.is_some() {
        background::keep_still();
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Glow, ..Default::default() };
    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            b.with_activate_ignoring_other_apps(false);
        }));
    }

    #[cfg(target_os = "macos")]
    if screenshot.is_none() {
        open_with::listen();
    }

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            if starts_background && cfg!(target_os = "macos") {
                background::on_window_start();
            }
            setup_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            // Ctrl with + and − zoom the picture; without this they would also scale the
            // whole interface
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            Ok(Box::new(app::App::new(cc, screenshot, open_path, capture, then)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn renders_backgrounds_and_snippet() {
        let base = sample::sample_image();
        let frame = [0, 0, base.width() as i32, base.height() as i32];
        let opened = [opened(&base)];
        std::fs::create_dir_all("shots").unwrap();
        for (i, mode) in [render::BgMode::Solid, render::BgMode::Gradient, render::BgMode::Image].into_iter().enumerate() {
            let mut s = render::Settings::default();
            s.mode = mode;
            s.aspect = 1;
            s.bg_image = Some(Arc::new(sample::bg_preset(i)));
            let (img, layout) = render::render(&opened, frame, egui::Color32::WHITE, &s);
            assert!(layout.out_w > base.width() && layout.out_h > base.height());
            img.save(format!("shots/test-bg-{i}.png")).unwrap();
        }
        let img = snippet::render_snippet(&snippet::SnippetOptions {
            code: snippet::SAMPLE_CODE,
            title: "example.c",
            lang: 0,
            theme: 0,
            frame: true,
            line_numbers: true,
        });
        assert!(img.width() > 100);
        img.save("shots/test-snippet.png").unwrap();
    }

    /// A picture as it lies on the sheet right after it is opened.
    fn opened(img: &image::RgbaImage) -> render::Shape {
        let (w, h) = (img.width() as f32, img.height() as f32);
        render::Shape::Image { a: [0.0, 0.0], b: [w, h], pic: Arc::new(render::Picture::whole(img)), src: [0.0, 0.0, w, h], angle: 0.0 }
    }

    #[test]
    fn window_icon_is_a_square_picture_with_clear_corners() {
        let icon = eframe::icon_data::from_png_bytes(ICON_PNG).expect("the icon is a valid PNG");
        assert_eq!((icon.width, icon.height), (256, 256));
        let alpha = |x: u32, y: u32| icon.rgba[((y * icon.width + x) * 4 + 3) as usize];
        assert_eq!(alpha(0, 0), 0, "the corner outside the rounded tile is transparent");
        assert_eq!(alpha(128, 128), 255, "the middle of the tile is opaque");
    }

    #[test]
    fn renders_every_shape() {
        use egui::Color32;
        use render::{FontChoice, Shape};
        let base = sample::sample_image();
        let frame = [0, 0, base.width() as i32, base.height() as i32];
        let red = Color32::from_rgb(0xe0, 0x1b, 0x24);
        let pic = Arc::new(render::Picture::new(sample::bg_preset(1)));
        let shapes = vec![
            opened(&base),
            Shape::Pen { pts: vec![[100.0, 100.0], [140.0, 130.0], [200.0, 150.0]], color: Color32::BLACK, width: 8.0 },
            Shape::Pen { pts: vec![[50.0, 50.0]], color: Color32::BLACK, width: 8.0 },
            Shape::Highlight { pts: vec![[100.0, 300.0], [400.0, 300.0]], color: Color32::from_rgba_unmultiplied(246, 211, 45, 102), width: 24.0 },
            Shape::Line { a: [100.0, 400.0], b: [300.0, 420.0], color: red, width: 5.0 },
            Shape::Arrow { a: [450.0, 450.0], b: [650.0, 300.0], color: red, width: 5.0, bend: vec![] },
            Shape::Arrow { a: [10.0, 10.0], b: [10.0, 10.0], color: red, width: 5.0, bend: vec![] },
            Shape::Rect { a: [300.0, 80.0], b: [500.0, 200.0], color: red, width: 4.0, fill: Color32::TRANSPARENT, angle: 0.0 },
            Shape::Oval { a: [520.0, 480.0], b: [700.0, 600.0], color: red, width: 4.0, fill: Color32::from_rgb(0x99, 0xc1, 0xf1), angle: 0.0 },
            Shape::Censor { a: [650.0, 100.0], b: [900.0, 350.0], block: 12.0, angle: 0.0 },
            Shape::Censor { a: [1050.0, 600.0], b: [1300.0, 900.0], block: 9.0, angle: 0.0 },
            Shape::Censor { a: [20.0, 20.0], b: [21.0, 21.0], block: 9.0, angle: 0.0 },
            Shape::Censor { a: [-50.0, -50.0], b: [-10.0, -10.0], block: 9.0, angle: 0.0 },
            Shape::Text { pos: [120.0, 480.0], text: "Hello, world!\nSecond line".into(), color: Color32::BLACK, size: 30.0, fill: Color32::WHITE, outline: Color32::from_rgb(0xf6, 0x61, 0x51), font: FontChoice::SansBold, area: [0.0, 0.0], angle: 0.0 },
            Shape::Text { pos: [120.0, 560.0], text: String::new(), color: Color32::BLACK, size: 30.0, fill: Color32::WHITE, outline: Color32::TRANSPARENT, font: FontChoice::Sans, area: [0.0, 0.0], angle: 0.0 },
            Shape::Text { pos: [400.0, 560.0], text: "mono".into(), color: Color32::WHITE, size: 22.0, fill: Color32::TRANSPARENT, outline: Color32::TRANSPARENT, font: FontChoice::Mono, area: [0.0, 0.0], angle: 0.0 },
            // turned shapes: a square on its corner, an oval, a censor block and a picture
            Shape::Rect { a: [330.0, 470.0], b: [430.0, 570.0], color: red, width: 4.0, fill: Color32::from_rgb(0xf9, 0xf0, 0x6b), angle: 45.0 },
            Shape::Oval { a: [720.0, 20.0], b: [900.0, 90.0], color: red, width: 4.0, fill: Color32::TRANSPARENT, angle: -20.0 },
            Shape::Censor { a: [100.0, 330.0], b: [260.0, 430.0], block: 10.0, angle: 30.0 },
            Shape::Image { a: [560.0, 330.0], b: [680.0, 405.0], pic: pic.clone(), src: [0.0, 0.0, pic.width() as f32, pic.height() as f32], angle: 25.0 },
            // a turned text, with a fill and an outline
            Shape::Text { pos: [60.0, 205.0], text: "Turned text\nПовёрнутый".into(), color: Color32::BLACK, size: 26.0, fill: Color32::WHITE, outline: Color32::from_rgb(0xf6, 0x61, 0x51), font: FontChoice::SansBold, area: [0.0, 0.0], angle: -30.0 },
            // a text in a box: the lines are broken to its width, and the fill covers its height
            Shape::Text { pos: [760.0, 420.0], text: "A longer note that does not fit on one line and so is broken. Перенос строк".into(), color: Color32::BLACK, size: 22.0, fill: Color32::WHITE, outline: Color32::TRANSPARENT, font: FontChoice::Sans, area: [220.0, 150.0], angle: 0.0 },
            Shape::Number { pos: [960.0, 520.0], radius: 18.0, color: Color32::BLACK, fill: Color32::from_rgb(0xf6, 0x61, 0x51), border: Color32::TRANSPARENT },
            Shape::Number { pos: [1010.0, 520.0], radius: 18.0, color: Color32::WHITE, fill: Color32::TRANSPARENT, border: Color32::WHITE },
            // a picture object: whole and shrunk, then a cropped part of it, enlarged
            Shape::Image { a: [1000.0, 80.0], b: [1240.0, 230.0], pic: pic.clone(), src: [0.0, 0.0, pic.width() as f32, pic.height() as f32], angle: 0.0 },
            Shape::Image { a: [1000.0, 260.0], b: [1300.0, 410.0], pic: pic.clone(), src: [200.0, 100.0, 300.0, 150.0], angle: 0.0 },
        ];
        let mut s = render::Settings::default();
        s.mode = render::BgMode::Solid;
        let (img, _) = render::render(&shapes, frame, Color32::WHITE, &s);
        img.save("shots/test-shapes.png").unwrap();
        let (img, layout) = render::render(&shapes, [300, 50, 600, 400], Color32::WHITE, &s);
        assert!(layout.out_w > 600);
        img.save("shots/test-shapes-crop.png").unwrap();
        let (img, _) = render::render(&shapes, [1099, 639, 1, 1], Color32::WHITE, &s);
        assert!(img.width() > 0);
        // a frame that reaches past the picture on every side
        let (img, layout) = render::render(&shapes, [-200, -100, 1500, 840], Color32::WHITE, &s);
        assert!(layout.out_w > 1500);
        img.save("shots/test-shapes-wider.png").unwrap();
    }
}
