//! Procedural pictures: the sample image and the image-background presets.

use crate::render::{from_pixmap, rounded_rect_path};
use egui::Color32;
use image::RgbaImage;
use tiny_skia as sk;

fn paint(c: Color32) -> sk::Paint<'static> {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let mut p = sk::Paint::default();
    p.set_color_rgba8(r, g, b, a);
    p.anti_alias = true;
    p
}

fn blur_rgba(img: &mut RgbaImage, r: u32) {
    let b = image::imageops::blur(img, r as f32);
    *img = b;
}

fn vgrad(pm: &mut sk::Pixmap, top: Color32, bottom: Color32) {
    let [r0, g0, b0, _] = top.to_array();
    let [r1, g1, b1, _] = bottom.to_array();
    let stops = vec![
        sk::GradientStop::new(0.0, sk::Color::from_rgba8(r0, g0, b0, 255)),
        sk::GradientStop::new(1.0, sk::Color::from_rgba8(r1, g1, b1, 255)),
    ];
    let h = pm.height() as f32;
    let w = pm.width() as f32;
    let shader = sk::LinearGradient::new(
        sk::Point::from_xy(0.0, 0.0),
        sk::Point::from_xy(w * 0.3, h),
        stops,
        sk::SpreadMode::Pad,
        sk::Transform::identity(),
    )
    .unwrap();
    let mut p = sk::Paint::default();
    p.shader = shader;
    pm.fill_rect(sk::Rect::from_xywh(0.0, 0.0, w, h).unwrap(), &p, sk::Transform::identity(), None);
}

/// A soft, blue, out-of-focus scene with a warm accent shape. Our own artwork.
pub fn sample_image() -> RgbaImage {
    let (w, h) = (1100u32, 640u32);
    let mut pm = sk::Pixmap::new(w, h).unwrap();
    vgrad(&mut pm, Color32::from_rgb(0x86, 0x9e, 0xd6), Color32::from_rgb(0x9d, 0xb3, 0xe6));
    // blurred diagonal stems
    let stems: [(f32, f32, f32, f32, f32, u8); 9] = [
        (-80.0, 520.0, 520.0, -60.0, 46.0, 120),
        (60.0, 700.0, 640.0, 40.0, 38.0, 100),
        (300.0, 700.0, 780.0, -40.0, 30.0, 90),
        (620.0, 700.0, 1180.0, 120.0, 44.0, 110),
        (760.0, 720.0, 1180.0, 330.0, 26.0, 80),
        (-40.0, 200.0, 420.0, 700.0, 22.0, 60),
        (900.0, -40.0, 1150.0, 420.0, 34.0, 70),
        (180.0, -40.0, 60.0, 700.0, 28.0, 60),
        (980.0, 700.0, 1060.0, -40.0, 18.0, 70),
    ];
    for (x0, y0, x1, y1, wd, a) in stems {
        let mut pb = sk::PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        let path = pb.finish().unwrap();
        let st = sk::Stroke { width: wd, line_cap: sk::LineCap::Round, ..Default::default() };
        pm.stroke_path(&path, &paint(Color32::from_rgba_unmultiplied(0xd8, 0xcf, 0xc8, a)), &st, sk::Transform::identity(), None);
    }
    let mut img = from_pixmap(pm);
    blur_rgba(&mut img, 9);
    let mut pm = crate::render::to_pixmap(&img);
    // a thin dark twig at the top
    let mut pb = sk::PathBuilder::new();
    pb.move_to(560.0, -10.0);
    pb.quad_to(700.0, 40.0, 790.0, 48.0);
    pb.move_to(690.0, 30.0);
    pb.line_to(705.0, 62.0);
    let st = sk::Stroke { width: 5.0, line_cap: sk::LineCap::Round, ..Default::default() };
    pm.stroke_path(&pb.finish().unwrap(), &paint(Color32::from_rgb(0x2a, 0x22, 0x24)), &st, sk::Transform::identity(), None);
    // warm accent: a rounded star-like leaf
    let (cx, cy) = (760.0f32, 210.0f32);
    let mut pb = sk::PathBuilder::new();
    let n = 10;
    for i in 0..=n {
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / n as f32;
        let r = if i % 2 == 0 { 120.0 } else { 58.0 };
        let (x, y) = (cx + r * a.cos(), cy + r * a.sin() * 0.95 + 20.0);
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    let leaf = pb.finish().unwrap();
    let stops = vec![
        sk::GradientStop::new(0.0, sk::Color::from_rgba8(0xff, 0xb0, 0x3a, 255)),
        sk::GradientStop::new(1.0, sk::Color::from_rgba8(0xe8, 0x42, 0x10, 255)),
    ];
    let mut lp = sk::Paint::default();
    lp.anti_alias = true;
    lp.shader = sk::RadialGradient::new(
        sk::Point::from_xy(cx, cy),
        0.0,
        sk::Point::from_xy(cx, cy + 20.0),
        130.0,
        stops,
        sk::SpreadMode::Pad,
        sk::Transform::identity(),
    )
    .unwrap();
    let st = sk::Stroke { width: 14.0, line_join: sk::LineJoin::Round, ..Default::default() };
    pm.fill_path(&leaf, &lp, sk::FillRule::Winding, sk::Transform::identity(), None);
    pm.stroke_path(&leaf, &lp, &st, sk::Transform::identity(), None);
    // stem of the leaf
    let mut pb = sk::PathBuilder::new();
    pb.move_to(cx, cy + 20.0);
    pb.quad_to(cx - 10.0, cy - 110.0, 705.0, 62.0);
    let st = sk::Stroke { width: 3.0, line_cap: sk::LineCap::Round, ..Default::default() };
    pm.stroke_path(&pb.finish().unwrap(), &paint(Color32::from_rgb(0xf0, 0xc8, 0xa8)), &st, sk::Transform::identity(), None);
    from_pixmap(pm)
}

pub const BG_PRESET_NAMES: [&str; 4] = ["Blocks", "Waves", "Blobs", "Mesh"];

pub fn bg_preset(i: usize) -> RgbaImage {
    let (w, h) = (960u32, 600u32);
    let mut pm = sk::Pixmap::new(w, h).unwrap();
    match i {
        0 => {
            // blue geometric blocks
            vgrad(&mut pm, Color32::from_rgb(0x1c, 0x5c, 0xc8), Color32::from_rgb(0x0d, 0x2f, 0x7a));
            let mut seed = 7u32;
            let mut rnd = || {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (seed >> 8) as f32 / (1u32 << 24) as f32
            };
            for gy in 0..6 {
                for gx in 0..10 {
                    let x = gx as f32 * 100.0 - 10.0 + rnd() * 20.0;
                    let y = gy as f32 * 104.0 - 10.0 + rnd() * 20.0;
                    let s = 70.0 + rnd() * 40.0;
                    let shade = 0.55 + rnd() * 0.45;
                    let c = Color32::from_rgb((0x3a as f32 * shade) as u8, (0x8e as f32 * shade + 40.0) as u8, (0xff as f32 * shade).min(255.0) as u8);
                    if let Some(p) = rounded_rect_path(x, y, s, s, 10.0) {
                        pm.fill_path(&p, &paint(c), sk::FillRule::Winding, sk::Transform::identity(), None);
                    }
                    let mut pb = sk::PathBuilder::new();
                    pb.move_to(x, y + s);
                    pb.line_to(x + s, y);
                    pb.line_to(x + s, y + s);
                    pb.close();
                    pm.fill_path(&pb.finish().unwrap(), &paint(Color32::from_rgba_unmultiplied(255, 255, 255, 40)), sk::FillRule::Winding, sk::Transform::identity(), None);
                }
            }
        }
        1 => {
            vgrad(&mut pm, Color32::from_rgb(0x24, 0x1e, 0x5e), Color32::from_rgb(0xe0, 0x5a, 0x8a));
            for k in 0..7 {
                let mut pb = sk::PathBuilder::new();
                let base = 120.0 + k as f32 * 75.0;
                pb.move_to(0.0, base);
                let mut x = 0.0;
                while x <= w as f32 {
                    let y = base + (x / 140.0 + k as f32).sin() * 40.0;
                    pb.line_to(x, y);
                    x += 12.0;
                }
                pb.line_to(w as f32, h as f32);
                pb.line_to(0.0, h as f32);
                pb.close();
                pm.fill_path(&pb.finish().unwrap(), &paint(Color32::from_rgba_unmultiplied(255, 190, 150, 30)), sk::FillRule::Winding, sk::Transform::identity(), None);
            }
        }
        2 => {
            pm.fill(sk::Color::from_rgba8(0xf4, 0xe8, 0xff, 255));
            let blobs = [
                (200.0, 160.0, 220.0, Color32::from_rgb(0xff, 0x9a, 0xc8)),
                (700.0, 140.0, 240.0, Color32::from_rgb(0x9a, 0xc8, 0xff)),
                (480.0, 480.0, 260.0, Color32::from_rgb(0xb8, 0xff, 0xd0)),
                (880.0, 520.0, 180.0, Color32::from_rgb(0xff, 0xe0, 0x8a)),
            ];
            for (x, y, r, c) in blobs {
                let p = sk::PathBuilder::from_circle(x, y, r).unwrap();
                pm.fill_path(&p, &paint(c), sk::FillRule::Winding, sk::Transform::identity(), None);
            }
            let mut img = from_pixmap(pm);
            blur_rgba(&mut img, 60);
            return img;
        }
        _ => {
            pm.fill(sk::Color::from_rgba8(0x10, 0x12, 0x2a, 255));
            let blobs = [
                (100.0, 80.0, 380.0, Color32::from_rgb(0x6a, 0x3c, 0xe8)),
                (860.0, 120.0, 360.0, Color32::from_rgb(0x1e, 0xb0, 0xc8)),
                (500.0, 600.0, 400.0, Color32::from_rgb(0xe8, 0x3c, 0x8c)),
            ];
            for (x, y, r, c) in blobs {
                let p = sk::PathBuilder::from_circle(x, y, r).unwrap();
                pm.fill_path(&p, &paint(c), sk::FillRule::Winding, sk::Transform::identity(), None);
            }
            let mut img = from_pixmap(pm);
            blur_rgba(&mut img, 90);
            return img;
        }
    }
    from_pixmap(pm)
}
