//! Taking a screenshot of the screen, per platform.

use image::RgbaImage;

/// Capture the whole screen (or what the system picker returns). Runs on a worker thread.
pub fn capture_screen() -> Result<RgbaImage, String> {
    // For automated checks: pretend to take a screenshot without any system dialog.
    if std::env::var_os("SKRINCHIK_FAKE_CAPTURE").is_some() {
        std::thread::sleep(std::time::Duration::from_millis(800));
        return Ok(crate::sample::bg_preset(3));
    }
    imp::capture()
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    fn portal() -> Result<PathBuf, String> {
        pollster::block_on(async {
            let req = ashpd::desktop::screenshot::Screenshot::request()
                .interactive(true)
                .modal(true)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let shot = req.response().map_err(|e| e.to_string())?;
            let uri = shot.uri().to_string();
            let path = uri.strip_prefix("file://").unwrap_or(&uri).to_string();
            Ok(PathBuf::from(percent_decode(&path)))
        })
    }

    fn percent_decode(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn cli(tmp: &PathBuf) -> Result<(), String> {
        let t = tmp.to_string_lossy().to_string();
        let tries: Vec<(&str, Vec<String>)> = vec![
            ("gnome-screenshot", vec!["-f".into(), t.clone()]),
            ("spectacle", vec!["-b".into(), "-n".into(), "-f".into(), "-o".into(), t.clone()]),
            ("grim", vec![t.clone()]),
            ("scrot", vec!["-o".into(), t.clone()]),
            ("import", vec!["-window".into(), "root".into(), t.clone()]),
        ];
        for (prog, args) in tries {
            if let Ok(st) = Command::new(prog).args(&args).status() {
                if st.success() && tmp.exists() {
                    return Ok(());
                }
            }
        }
        Err("no screenshot tool answered".into())
    }

    pub fn capture() -> Result<RgbaImage, String> {
        let path = match portal() {
            Ok(p) => p,
            Err(portal_err) => {
                let tmp = std::env::temp_dir().join(format!("skrinchik-capture-{}.png", std::process::id()));
                let _ = std::fs::remove_file(&tmp);
                cli(&tmp).map_err(|e| format!("Screen capture failed ({portal_err}; {e})"))?;
                tmp
            }
        };
        image::open(&path).map(|i| i.to_rgba8()).map_err(|e| e.to_string())
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use super::*;

    pub fn capture() -> Result<RgbaImage, String> {
        let monitors = xcap::Monitor::all().map_err(|e| e.to_string())?;
        let mon = monitors
            .iter()
            .find(|m| m.is_primary().unwrap_or(false))
            .or(monitors.first())
            .ok_or("no monitor found")?;
        let img = mon.capture_image().map_err(|e| e.to_string())?;
        let (w, h) = (img.width(), img.height());
        RgbaImage::from_raw(w, h, img.into_raw()).ok_or_else(|| "bad capture".to_string())
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod imp {
    use super::*;
    pub fn capture() -> Result<RgbaImage, String> {
        Err("Screen capture is not supported on this system".into())
    }
}
