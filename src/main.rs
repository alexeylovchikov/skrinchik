#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod background;
mod capture;
mod catalog;
mod cover;
mod models;
mod ocr;
mod picker;
mod preferences;
mod render;
mod sample;
mod snippet;
mod widgets;

use std::sync::Arc;

pub const APP_NAME: &str = "Skrinchik";
/// Wayland app id and X11 window class: a desktop entry with this name gives the window its icon.
pub const APP_ID: &str = "skrinchik";
/// The window icon, rendered from `assets/icon/skrinchik.svg`.
static ICON_PNG: &[u8] = include_bytes!("../assets/icon/skrinchik-256.png");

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
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot: Option<std::path::PathBuf> = None;
    let mut open_path: Option<std::path::PathBuf> = None;
    // started for one screenshot: the window stays hidden until the picker covers the screen
    let mut capture = false;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--background" {
            background::run();
            return Ok(());
        }
        if args[i] == "--capture" {
            capture = true;
        }
        if args[i] == "--screenshot" && i + 1 < args.len() {
            screenshot = Some(args[i + 1].clone().into());
            i += 2;
            continue;
        }
        if !args[i].starts_with("--") {
            open_path = Some(args[i].clone().into());
        }
        i += 1;
    }

    let size = if screenshot.is_some() { [930.0, 700.0] } else { [1060.0, 760.0] };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_app_id(APP_ID)
        .with_inner_size(size)
        .with_min_inner_size([720.0, 520.0])
        .with_decorations(false)
        .with_resizable(true);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(ICON_PNG) {
        viewport = viewport.with_icon(icon);
    }
    // On Wayland the window can't be hidden, so it is made see-through during a capture.
    if app::is_wayland() {
        viewport = viewport.with_transparent(true);
    }
    if capture {
        viewport = viewport.with_visible(false);
    }
    if screenshot.is_none() && !capture {
        background::on_window_start();
    }
    if screenshot.is_some() {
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

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            setup_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(app::App::new(cc, screenshot, open_path, capture)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn renders_backgrounds_and_snippet() {
        let base = Arc::new(sample::sample_image());
        std::fs::create_dir_all("shots").unwrap();
        for (i, mode) in [render::BgMode::Solid, render::BgMode::Gradient, render::BgMode::Image].into_iter().enumerate() {
            let mut s = render::Settings::default();
            s.mode = mode;
            s.aspect = 1;
            s.bg_image = Some(Arc::new(sample::bg_preset(i)));
            let (img, layout) = render::render(&base, &[], None, &s);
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
        let base = Arc::new(sample::sample_image());
        let red = Color32::from_rgb(0xe0, 0x1b, 0x24);
        let pic = Arc::new(render::Picture::new(sample::bg_preset(1)));
        let shapes = vec![
            Shape::Pen { pts: vec![[100.0, 100.0], [140.0, 130.0], [200.0, 150.0]], color: Color32::BLACK, width: 8.0 },
            Shape::Pen { pts: vec![[50.0, 50.0]], color: Color32::BLACK, width: 8.0 },
            Shape::Highlight { pts: vec![[100.0, 300.0], [400.0, 300.0]], color: Color32::from_rgba_unmultiplied(246, 211, 45, 102), width: 24.0 },
            Shape::Line { a: [100.0, 400.0], b: [300.0, 420.0], color: red, width: 5.0 },
            Shape::Arrow { a: [450.0, 450.0], b: [650.0, 300.0], color: red, width: 5.0 },
            Shape::Arrow { a: [10.0, 10.0], b: [10.0, 10.0], color: red, width: 5.0 },
            Shape::Rect { a: [300.0, 80.0], b: [500.0, 200.0], color: red, width: 4.0, fill: Color32::TRANSPARENT },
            Shape::Oval { a: [520.0, 480.0], b: [700.0, 600.0], color: red, width: 4.0, fill: Color32::from_rgb(0x99, 0xc1, 0xf1) },
            Shape::Censor { a: [650.0, 100.0], b: [900.0, 350.0], block: 12.0 },
            Shape::Censor { a: [1050.0, 600.0], b: [1300.0, 900.0], block: 9.0 },
            Shape::Censor { a: [20.0, 20.0], b: [21.0, 21.0], block: 9.0 },
            Shape::Censor { a: [-50.0, -50.0], b: [-10.0, -10.0], block: 9.0 },
            Shape::Text { pos: [120.0, 480.0], text: "Hello, world!\nSecond line".into(), color: Color32::BLACK, size: 30.0, fill: Color32::WHITE, outline: Color32::from_rgb(0xf6, 0x61, 0x51), font: FontChoice::SansBold },
            Shape::Text { pos: [120.0, 560.0], text: String::new(), color: Color32::BLACK, size: 30.0, fill: Color32::WHITE, outline: Color32::TRANSPARENT, font: FontChoice::Sans },
            Shape::Text { pos: [400.0, 560.0], text: "mono".into(), color: Color32::WHITE, size: 22.0, fill: Color32::TRANSPARENT, outline: Color32::TRANSPARENT, font: FontChoice::Mono },
            Shape::Number { pos: [960.0, 520.0], radius: 18.0, color: Color32::BLACK, fill: Color32::from_rgb(0xf6, 0x61, 0x51), border: Color32::TRANSPARENT },
            Shape::Number { pos: [1010.0, 520.0], radius: 18.0, color: Color32::WHITE, fill: Color32::TRANSPARENT, border: Color32::WHITE },
            // a picture object: whole and shrunk, then a cropped part of it, enlarged
            Shape::Image { a: [1000.0, 80.0], b: [1240.0, 230.0], pic: pic.clone(), src: [0.0, 0.0, pic.width() as f32, pic.height() as f32] },
            Shape::Image { a: [1000.0, 260.0], b: [1300.0, 410.0], pic: pic.clone(), src: [200.0, 100.0, 300.0, 150.0] },
        ];
        let mut s = render::Settings::default();
        s.mode = render::BgMode::Solid;
        let (img, _) = render::render(&base, &shapes, None, &s);
        img.save("shots/test-shapes.png").unwrap();
        let (img, layout) = render::render(&base, &shapes, Some([300, 50, 600, 400]), &s);
        assert!(layout.out_w > 600);
        img.save("shots/test-shapes-crop.png").unwrap();
        let (img, _) = render::render(&base, &shapes, Some([1099, 639, 1, 1]), &s);
        assert!(img.width() > 0);
    }
}
