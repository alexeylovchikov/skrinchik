//! Text recognition with the Tesseract engine that is built into the program.

use crate::i18n::{tr, trf};
use crate::models;
use image::RgbaImage;
use std::path::Path;
use tesseract_rs::TesseractAPI;

/// Small pictures are enlarged before recognition: text on a screenshot is a few pixels high,
/// and the engine reads it far better at twice that size. Measured on English and Russian
/// text set at 11 px: 41 of 62 words right as it is, 58 at twice the size; at 13 and 15 px
/// twice the size gets every word, and larger factors do no better.
const UPSCALE_BELOW_PIXELS: u64 = 6_000_000;

/// The pixels the engine is given: three bytes per pixel, anything see-through laid on white.
pub struct Page {
    pub rgb: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub fn prepare(img: &RgbaImage) -> Page {
    let scaled;
    let img = if (img.width() as u64) * (img.height() as u64) < UPSCALE_BELOW_PIXELS && img.width() > 0 && img.height() > 0 {
        scaled = image::imageops::resize(img, img.width() * 2, img.height() * 2, image::imageops::FilterType::CatmullRom);
        &scaled
    } else {
        img
    };
    let mut rgb = Vec::with_capacity(img.width() as usize * img.height() as usize * 3);
    for p in img.pixels() {
        let a = p[3] as u32;
        for c in 0..3 {
            rgb.push(((p[c] as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
        }
    }
    Page { rgb, width: img.width(), height: img.height() }
}

/// Tesseract's way of naming several languages at once.
pub fn language_arg(langs: &[&str]) -> String {
    langs.join("+")
}

/// Removes trailing spaces and the blank lines the engine puts at the ends.
pub fn tidy(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end()).collect();
    lines.join("\n").trim_matches(['\n', '\x0c']).to_string()
}

/// Reads the text in `img` with the given languages, whose models are in `tessdata`.
/// Slow: call it off the UI thread.
pub fn recognize(img: &RgbaImage, tessdata: &Path, langs: &[&str]) -> Result<String, String> {
    if langs.is_empty() {
        return Err(tr("No language is chosen.").into());
    }
    if img.width() == 0 || img.height() == 0 {
        return Ok(String::new());
    }
    // The engine is handed the files unchecked, and it can bring the whole program down on a
    // broken one, so each is looked at first.
    for code in langs {
        if !models::looks_like_model(&models::model_path(tessdata, code)) {
            let name = models::find(code).map_or(*code, |m| tr(m.name));
            return Err(trf("The {} model is missing or damaged. Delete it and download it again.", &[&name]));
        }
    }
    let Some(dir) = tessdata.to_str() else {
        return Err(trf("The models folder has a name the recognition engine cannot use: {}", &[&tessdata.display()]));
    };
    let page = prepare(img);
    let (w, h) = (page.width as i32, page.height as i32);
    let fail = |what: &str, e: tesseract_rs::TesseractError| {
        let mut msg = format!("{what}: {e}.");
        if cfg!(windows) && !dir.is_ascii() {
            // The program's manifest makes such paths work from Windows 10 version 1903 on.
            msg.push_str(&trf(" The models folder ({}) has letters outside the basic Latin alphabet in its path, which the engine cannot open on older versions of Windows; set SKRINCHIK_DATA_DIR to a folder with a plain path.", &[&dir]));
        }
        msg
    };
    let api = TesseractAPI::new();
    api.init(dir, &language_arg(langs)).map_err(|e| fail(tr("The recognition engine could not load the language models"), e))?;
    api.set_image(&page.rgb, w, h, 3, w * 3).map_err(|e| fail(tr("The picture could not be handed to the recognition engine"), e))?;
    // Screenshots carry no resolution; without one the engine guesses and warns.
    let _ = api.set_source_resolution(144);
    let text = api.get_utf8_text().map_err(|e| fail(tr("Recognition failed"), e))?;
    Ok(tidy(&text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{FontChoice, draw_text, from_pixmap, to_pixmap};
    use egui::Color32;

    /// White picture with black lines of text, at the size text has on a screenshot.
    fn picture(lines: &[&str]) -> RgbaImage {
        let white = RgbaImage::from_pixel(900, 60 + 40 * lines.len() as u32, image::Rgba([255, 255, 255, 255]));
        let mut pm = to_pixmap(&white);
        for (i, line) in lines.iter().enumerate() {
            draw_text(&mut pm, line, 30.0, 30.0 + 40.0 * i as f32, 20.0, FontChoice::Sans, Color32::BLACK);
        }
        from_pixmap(pm)
    }

    #[test]
    fn page_is_flattened_on_white_and_enlarged() {
        let mut img = RgbaImage::from_pixel(4, 2, image::Rgba([10, 20, 30, 255]));
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        let page = prepare(&img);
        assert_eq!((page.width, page.height), (8, 4));
        assert_eq!(page.rgb.len(), 8 * 4 * 3);
        // big pictures stay as they are, and a clear pixel becomes white
        let mut big = RgbaImage::from_pixel(3000, 2000, image::Rgba([10, 20, 30, 255]));
        big.put_pixel(0, 0, image::Rgba([200, 0, 0, 0]));
        big.put_pixel(1, 0, image::Rgba([0, 0, 0, 128]));
        let page = prepare(&big);
        assert_eq!((page.width, page.height), (3000, 2000));
        assert_eq!(&page.rgb[..9], &[255, 255, 255, 127, 127, 127, 10, 20, 30]);
        // nothing to read in an empty picture
        assert_eq!(prepare(&RgbaImage::new(0, 0)).rgb.len(), 0);
    }

    #[test]
    fn text_is_tidied() {
        assert_eq!(tidy("\n\nHello  \nworld \n\n\x0c"), "Hello\nworld");
        assert_eq!(tidy("one  \n\ntwo\n\n"), "one\n\ntwo");
        assert_eq!(tidy(""), "");
        assert_eq!(language_arg(&["eng", "rus"]), "eng+rus");
    }

    #[test]
    fn missing_and_damaged_models_are_reported_not_loaded() {
        let dir = std::env::temp_dir().join(format!("skrinchik-test-{}-ocr", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let img = picture(&["Hello"]);
        assert!(recognize(&img, &dir, &[]).is_err());
        let e = recognize(&img, &dir, &["eng"]).unwrap_err();
        assert!(e.contains("English"), "{e}");
        std::fs::write(models::model_path(&dir, "rus"), b"<html>Not Found</html>").unwrap();
        let e = recognize(&img, &dir, &["rus"]).unwrap_err();
        assert!(e.contains("Russian"), "{e}");
        assert_eq!(recognize(&RgbaImage::new(0, 0), &dir, &["eng"]), Ok(String::new()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The folder with `eng.traineddata` and `rus.traineddata` for the tests that really read a
    /// picture. The tests must not download anything, so they run only when
    /// `SKRINCHIK_TEST_TESSDATA` names such a folder (CI fetches the two files in a step of
    /// its own) and are skipped otherwise.
    fn test_models() -> Option<std::path::PathBuf> {
        let dir = std::env::var_os("SKRINCHIK_TEST_TESSDATA").map(std::path::PathBuf::from)?;
        let found = models::installed_in(&dir);
        (found.contains(&"eng") && found.contains(&"rus")).then_some(dir)
    }

    const LINES: [&str; 3] = ["The quick brown fox jumps over the lazy dog", "Съешь ещё этих мягких французских булок", "Invoice 2026: итого 15 300 тенге"];

    #[test]
    fn reads_english_and_russian() {
        let Some(dir) = test_models() else {
            eprintln!("skipped: SKRINCHIK_TEST_TESSDATA does not name a folder with the English and Russian models");
            return;
        };
        let img = picture(&LINES);
        let text = recognize(&img, &dir, &["eng", "rus"]).unwrap();
        eprintln!("{text}");
        for word in ["quick", "brown", "lazy", "мягких", "французских", "булок", "Invoice", "итого", "тенге"] {
            assert!(text.contains(word), "{word:?} is not in {text:?}");
        }
        // with only one language the other one's words are not read
        let only_eng = recognize(&img, &dir, &["eng"]).unwrap();
        assert!(only_eng.contains("quick") && !only_eng.contains("булок"));
    }

    /// A user folder often has a name in the user's own language, and the models live under it.
    #[test]
    fn reads_models_from_a_folder_with_a_non_latin_name() {
        let Some(src) = test_models() else {
            eprintln!("skipped: SKRINCHIK_TEST_TESSDATA does not name a folder with the English and Russian models");
            return;
        };
        let dir = std::env::temp_dir().join(format!("skrinchik-test-{}", std::process::id())).join("Әлия Иванова").join("tessdata");
        std::fs::create_dir_all(&dir).unwrap();
        for code in ["eng", "rus"] {
            std::fs::copy(models::model_path(&src, code), models::model_path(&dir, code)).unwrap();
        }
        let text = recognize(&picture(&LINES), &dir, &["eng", "rus"]);
        std::fs::remove_dir_all(dir.parent().unwrap().parent().unwrap()).unwrap();
        let text = text.unwrap();
        assert!(text.contains("quick") && text.contains("булок"), "{text:?}");
    }
}
