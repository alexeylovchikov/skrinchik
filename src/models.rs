//! Language models for text recognition: where they live on disk, which ones are installed,
//! downloading one, and remembering which languages the user wants to read.

pub use crate::catalog::{CATALOG, Model, SOURCE_COMMIT};
use crate::i18n::{tr, trf};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

const APP_DIR: &str = "Skrinchik";
const MODEL_EXT: &str = "traineddata";
const SETTINGS_FILE: &str = "settings.txt";
const LANGUAGES_KEY: &str = "ocr_languages";

// ------------------------------------------------------------ catalogue

pub fn find(code: &str) -> Option<&'static Model> {
    CATALOG.iter().find(|m| m.code == code)
}

/// Where a model is downloaded from.
pub fn model_url(m: &Model) -> String {
    format!("https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/{SOURCE_COMMIT}/{}.{MODEL_EXT}", m.code)
}

/// The models whose name (English or in the interface language), own name or code contains
/// every word of `query`, sorted by the name they are shown under.
pub fn search(query: &str) -> Vec<&'static Model> {
    search_in(crate::i18n::lang(), query)
}

pub fn search_in(lang: crate::i18n::Lang, query: &str) -> Vec<&'static Model> {
    use crate::i18n::tr_in;
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    let mut found: Vec<&'static Model> = CATALOG
        .iter()
        .filter(|m| {
            let hay = format!("{} {} {} {}", m.name, tr_in(lang, m.name), m.native, m.code).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    // the catalogue is sorted by English name
    if lang != crate::i18n::Lang::En {
        found.sort_by_key(|m| crate::i18n::sort_key(tr_in(lang, m.name)));
    }
    found
}

/// "4.1 MB", "431 KB".
pub fn human_size(bytes: u64) -> String {
    const MB: f64 = 1_000_000.0;
    if bytes as f64 >= MB { format!("{:.1} {}", bytes as f64 / MB, tr("MB")) } else { format!("{:.0} {}", (bytes as f64 / 1000.0).max(1.0), tr("KB")) }
}

// ------------------------------------------------------------ places on disk

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Os {
    Linux,
    Mac,
    Windows,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

fn abs(v: Option<String>) -> Option<PathBuf> {
    v.map(PathBuf::from).filter(|p| p.is_absolute())
}

/// The per-user directory for the app's data (the downloaded models), by the rules of each
/// system: `$XDG_DATA_HOME` or `~/.local/share` on Linux, `~/Library/Application Support`
/// on macOS, `%LOCALAPPDATA%` on Windows.
pub fn data_dir_for(os: Os, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    match os {
        Os::Linux => abs(env("XDG_DATA_HOME")).or_else(|| abs(env("HOME")).map(|h| h.join(".local").join("share"))).map(|d| d.join(APP_DIR.to_lowercase())),
        Os::Mac => abs(env("HOME")).map(|h| h.join("Library").join("Application Support").join(APP_DIR)),
        Os::Windows => abs(env("LOCALAPPDATA")).or_else(|| abs(env("USERPROFILE")).map(|h| h.join("AppData").join("Local"))).map(|d| d.join(APP_DIR)),
    }
}

/// The per-user directory for the app's settings: `$XDG_CONFIG_HOME` or `~/.config` on Linux,
/// `~/Library/Application Support` on macOS, `%APPDATA%` on Windows.
pub fn config_dir_for(os: Os, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    match os {
        Os::Linux => abs(env("XDG_CONFIG_HOME")).or_else(|| abs(env("HOME")).map(|h| h.join(".config"))).map(|d| d.join(APP_DIR.to_lowercase())),
        Os::Mac => abs(env("HOME")).map(|h| h.join("Library").join("Application Support").join(APP_DIR)),
        Os::Windows => abs(env("APPDATA")).or_else(|| abs(env("USERPROFILE")).map(|h| h.join("AppData").join("Roaming"))).map(|d| d.join(APP_DIR)),
    }
}

fn real_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The directory of the app's data. `SKRINCHIK_DATA_DIR` moves it elsewhere.
pub fn data_dir() -> Option<PathBuf> {
    abs(real_env("SKRINCHIK_DATA_DIR")).or_else(|| data_dir_for(Os::current(), &real_env))
}

/// The directory the models are kept in.
pub fn tessdata_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("tessdata"))
}

/// The file the settings are kept in.
pub fn settings_file() -> Option<PathBuf> {
    settings_path()
}

fn settings_path() -> Option<PathBuf> {
    abs(real_env("SKRINCHIK_CONFIG_DIR")).or_else(|| config_dir_for(Os::current(), &real_env)).map(|d| d.join(SETTINGS_FILE))
}

pub fn model_path(dir: &Path, code: &str) -> PathBuf {
    dir.join(format!("{code}.{MODEL_EXT}"))
}

// ------------------------------------------------------------ installed models

/// Whether the bytes are laid out like a Tesseract model: a count of parts, then for each
/// part its place in the file, in order. This catches empty and cut-off files, error pages
/// saved as a model and other junk before the recognition engine is given the file.
pub fn check_model_header(head: &[u8], file_len: u64) -> bool {
    let Some(count) = head.get(..4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) else { return false };
    if !(1..=64).contains(&count) {
        return false;
    }
    let table_end = 4 + count as usize * 8;
    let Some(table) = head.get(4..table_end) else { return false };
    let mut last = table_end as i64 - 1;
    let mut parts = 0;
    for entry in table.chunks_exact(8) {
        let off = i64::from_le_bytes(entry.try_into().unwrap());
        if off == -1 {
            continue;
        }
        if off <= last || off as u64 >= file_len {
            return false;
        }
        last = off;
        parts += 1;
    }
    parts > 0
}

/// Reads the start of the file and applies [`check_model_header`].
pub fn looks_like_model(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let Ok(len) = f.metadata().map(|m| m.len()) else { return false };
    let mut head = Vec::new();
    if (&mut f).take(4 + 64 * 8).read_to_end(&mut head).is_err() {
        return false;
    }
    check_model_header(&head, len)
}

/// Codes of the catalogue's models that are in `dir` and look intact, in catalogue order.
pub fn installed_in(dir: &Path) -> Vec<&'static str> {
    CATALOG.iter().filter(|m| looks_like_model(&model_path(dir, m.code))).map(|m| m.code).collect()
}

pub fn remove_model(dir: &Path, code: &str) -> std::io::Result<()> {
    match std::fs::remove_file(model_path(dir, code)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Deletes what interrupted downloads left behind. Files younger than `min_age` are kept:
/// they may belong to a download that is running in another window of the app.
pub fn sweep_partial(dir: &Path, min_age: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "part") {
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|age| age >= min_age);
            if old {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

// ------------------------------------------------------------ chosen languages

/// Reads the chosen languages out of the settings text. Unknown codes and repeats are dropped,
/// so a damaged or hand-edited file can do no harm.
pub fn parse_languages(settings: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for line in settings.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        if key.trim() != LANGUAGES_KEY {
            continue;
        }
        out.clear();
        for code in value.split('+') {
            if let Some(m) = find(code.trim()) {
                if !out.contains(&m.code) {
                    out.push(m.code);
                }
            }
        }
    }
    out
}

pub fn format_languages(langs: &[&str]) -> String {
    format!("{LANGUAGES_KEY} = {}\n", langs.join("+"))
}

pub fn load_languages() -> Vec<&'static str> {
    settings_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse_languages(&t)).unwrap_or_default()
}

pub fn save_languages(langs: &[&str]) -> std::io::Result<()> {
    write_setting(LANGUAGES_KEY, &langs.join("+"))
}

// ------------------------------------------------------------ other settings

/// The value of one `key = value` line of the settings file, if there is one.
pub fn read_setting(key: &str) -> Option<String> {
    let text = std::fs::read_to_string(settings_path()?).ok()?;
    setting_in(&text, key)
}

pub fn setting_in(text: &str, key: &str) -> Option<String> {
    text.lines().filter_map(|l| l.split_once('=')).filter(|(k, _)| k.trim() == key).last().map(|(_, v)| v.trim().to_string())
}

/// Sets one `key = value` line of the settings file, keeping the other lines as they are.
pub fn write_setting(key: &str, value: &str) -> std::io::Result<()> {
    let path = settings_path().ok_or_else(|| std::io::Error::other("no settings directory"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    std::fs::write(path, with_setting(&old, key, value))
}

pub fn with_setting(text: &str, key: &str, value: &str) -> String {
    let mut out: String = text.lines().filter(|l| l.split_once('=').is_none_or(|(k, _)| k.trim() != key)).map(|l| format!("{l}
")).collect();
    out.push_str(&format!("{key} = {value}
"));
    out
}

// ------------------------------------------------------------ downloading

/// Shared between a download and the window that shows it.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DownloadError {
    /// No connection, name not found, timed out, connection dropped.
    Network(String),
    /// The server answered, but not with the file.
    Status(u16),
    /// The file arrived with the wrong length or contents.
    Damaged,
    /// The file could not be written.
    Disk(String),
    Cancelled,
}

impl DownloadError {
    /// A sentence for the user.
    pub fn message(&self) -> String {
        match self {
            DownloadError::Network(_) => tr("Couldn't reach the download server. Check the internet connection and try again.").into(),
            DownloadError::Status(code) => trf("The download server answered with error {}. Try again later.", &[&code]),
            DownloadError::Damaged => tr("The file arrived damaged and was thrown away. Try again.").into(),
            DownloadError::Disk(e) => trf("Couldn't save the file: {}", &[&e]),
            DownloadError::Cancelled => tr("Download cancelled.").into(),
        }
    }
}

/// The checksum git gives a file: SHA-1 over a short header and the contents.
pub struct BlobHasher(sha1::Sha1);

impl BlobHasher {
    pub fn new(len: u64) -> Self {
        use sha1::Digest;
        let mut h = sha1::Sha1::new();
        h.update(format!("blob {len}\0").as_bytes());
        BlobHasher(h)
    }
    pub fn update(&mut self, data: &[u8]) {
        use sha1::Digest;
        self.0.update(data);
    }
    pub fn hex(self) -> String {
        use sha1::Digest;
        self.0.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

static PART_NO: AtomicU64 = AtomicU64::new(0);

/// Downloads `url` into `dir` as the model `code`. The data goes to a temporary file first and
/// takes the model's name only after its length and checksum have been found right, so a
/// model file in `dir` is always a whole one. Nothing is left behind on failure.
pub fn download(url: &str, dir: &Path, code: &str, size: u64, blob_sha1: &str, progress: &Progress) -> Result<(), DownloadError> {
    std::fs::create_dir_all(dir).map_err(|e| DownloadError::Disk(e.to_string()))?;
    let part = dir.join(format!("{code}.{}-{}.part", std::process::id(), PART_NO.fetch_add(1, Ordering::Relaxed)));
    let res = fetch(url, &part, size, blob_sha1, progress).and_then(|()| std::fs::rename(&part, model_path(dir, code)).map_err(|e| DownloadError::Disk(e.to_string())));
    if res.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    res
}

/// Asks the server for `url` and hands what comes to `take`, piece by piece; how many bytes
/// came. More than `size` bytes is taken for a damaged file.
pub fn receive(url: &str, size: u64, progress: &Progress, take: &mut dyn FnMut(&[u8]) -> Result<(), DownloadError>) -> Result<u64, DownloadError> {
    let net = |e: ureq::Error| match e {
        ureq::Error::StatusCode(code) => DownloadError::Status(code),
        other => DownloadError::Network(other.to_string()),
    };
    let config = ureq::Agent::config_builder()
        .timeout_resolve(Some(Duration::from_secs(20)))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        // a connection that goes quiet is given up on; a slow one that keeps coming is not
        .timeout_per_read(Some(Duration::from_secs(30)))
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build();
    let agent: ureq::Agent = config.into();
    let mut response = agent.get(url).call().map_err(net)?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(DownloadError::Status(status));
    }
    let mut body = response.body_mut().as_reader();
    let mut got: u64 = 0;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(DownloadError::Network(e.to_string())),
        };
        got += n as u64;
        if got > size {
            return Err(DownloadError::Damaged);
        }
        take(&buf[..n])?;
        progress.done.store(got, Ordering::Relaxed);
    }
    Ok(got)
}

fn fetch(url: &str, part: &Path, size: u64, blob_sha1: &str, progress: &Progress) -> Result<(), DownloadError> {
    let mut file: Option<std::fs::File> = None;
    let mut hasher = BlobHasher::new(size);
    let got = receive(url, size, progress, &mut |data| {
        // the file appears only when the server has started to send it
        if file.is_none() {
            file = Some(std::fs::File::create(part).map_err(|e| DownloadError::Disk(e.to_string()))?);
        }
        hasher.update(data);
        file.as_mut().map_or(Ok(()), |f| f.write_all(data)).map_err(|e| DownloadError::Disk(e.to_string()))
    })?;
    if got != size || hasher.hex() != blob_sha1 {
        return Err(if got < size { DownloadError::Network("the connection closed early".into()) } else { DownloadError::Damaged });
    }
    let Some(file) = file else { return Err(DownloadError::Damaged) };
    file.sync_all().map_err(|e| DownloadError::Disk(e.to_string()))?;
    drop(file);
    if !looks_like_model(part) {
        return Err(DownloadError::Damaged);
    }
    Ok(())
}

/// Downloads a model of the catalogue into `dir`.
pub fn download_model(m: &Model, dir: &Path, progress: &Progress) -> Result<(), DownloadError> {
    download(&model_url(m), dir, m.code, m.size, m.blob_sha1, progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::net::TcpListener;

    /// A file that is laid out like a model: `parts` parts of `part_len` bytes each.
    fn fake_model(parts: usize, part_len: usize) -> Vec<u8> {
        let count = 24usize;
        let mut v = (count as u32).to_le_bytes().to_vec();
        let table_end = 4 + count * 8;
        for i in 0..count {
            let off: i64 = if i < parts { (table_end + i * part_len) as i64 } else { -1 };
            v.extend_from_slice(&off.to_le_bytes());
        }
        v.extend((0..parts * part_len).map(|i| (i % 251) as u8));
        v
    }

    fn blob_sha1(data: &[u8]) -> String {
        let mut h = BlobHasher::new(data.len() as u64);
        h.update(data);
        h.hex()
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("skrinchik-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    /// Answers one request on this machine with the given bytes and returns the address to ask.
    fn serve_once(response: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x.traineddata", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut req = Vec::new();
                let mut b = [0u8; 1];
                while !req.ends_with(b"\r\n\r\n") {
                    match s.read(&mut b) {
                        Ok(1) => req.push(b[0]),
                        _ => break,
                    }
                }
                let _ = s.write_all(&response);
                let _ = s.flush();
            }
        });
        url
    }

    fn http(status: &str, declared_len: usize, body: &[u8]) -> Vec<u8> {
        let mut r = format!("HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nContent-Length: {declared_len}\r\nConnection: close\r\n\r\n").into_bytes();
        r.extend_from_slice(body);
        r
    }

    #[test]
    fn catalogue_is_consistent() {
        let mut codes = HashSet::new();
        for m in CATALOG.iter() {
            assert!(codes.insert(m.code), "{} is listed twice", m.code);
            assert!(!m.code.is_empty() && m.code.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "odd code {}", m.code);
            assert!(!m.name.is_empty());
            assert!(m.size > 100_000, "{} is too small to be a model", m.code);
            assert!(m.blob_sha1.len() == 40 && m.blob_sha1.chars().all(|c| c.is_ascii_hexdigit()));
        }
        assert!(CATALOG.windows(2).all(|w| w[0].name.to_lowercase() < w[1].name.to_lowercase()), "the list is not sorted by name");
        for skipped in ["osd", "equ", "frk"] {
            assert!(find(skipped).is_none());
        }
        assert_eq!(find("eng").unwrap().size, 4_113_088);
        assert_eq!(find("rus").unwrap().size, 3_861_738);
        assert_eq!(find("kaz").unwrap().size, 4_734_644);
        assert_eq!(find("kaz").unwrap().name, "Kazakh");
    }

    #[test]
    fn names_can_be_drawn_with_the_app_font() {
        use ab_glyph::Font;
        let font = ab_glyph::FontRef::try_from_slice(crate::render::font_regular_bytes()).unwrap();
        for m in CATALOG.iter() {
            for ch in m.name.chars().chain(m.native.chars()) {
                assert!(font.glyph_id(ch).0 != 0, "the font has no glyph for {ch:?} in the name of {}", m.code);
            }
        }
    }

    #[test]
    fn download_address_names_the_pinned_commit() {
        let url = model_url(find("rus").unwrap());
        assert_eq!(url, format!("https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/{SOURCE_COMMIT}/rus.traineddata"));
        assert_eq!(SOURCE_COMMIT.len(), 40);
    }

    #[test]
    fn search_matches_names_and_codes() {
        let codes = |q: &str| search(q).iter().map(|m| m.code).collect::<Vec<_>>();
        assert_eq!(search("").len(), CATALOG.len());
        assert_eq!(search("   ").len(), CATALOG.len());
        assert_eq!(codes("russian"), ["rus"]);
        assert_eq!(codes("РУССКИЙ"), ["rus"]);
        assert_eq!(codes("қазақ"), ["kaz"]);
        assert_eq!(codes("kaz"), ["kaz"]);
        assert_eq!(codes("ENGLISH"), ["eng", "enm"]);
        assert_eq!(codes("vertical chinese"), ["chi_sim_vert", "chi_tra_vert"]);
        assert!(codes("no such language").is_empty());
    }

    #[test]
    fn search_knows_the_names_in_the_interface_language() {
        use crate::i18n::{Lang, tr_in};
        let codes = |lang, q: &str| search_in(lang, q).iter().map(|m| m.code).collect::<Vec<_>>();
        assert_eq!(codes(Lang::Ru, "немецкий"), ["deu", "deu_latf"]);
        assert_eq!(codes(Lang::Ru, "german"), ["deu", "deu_latf"], "the English name still finds it");
        assert_eq!(codes(Lang::Kk, "неміс"), ["deu", "deu_latf"]);
        assert_eq!(codes(Lang::Kk, "ағылшын"), ["eng", "enm"]);
        assert!(codes(Lang::En, "немецкий").is_empty());
        for lang in [Lang::Ru, Lang::Kk] {
            let all = search_in(lang, "");
            assert_eq!(all.len(), CATALOG.len());
            let key = |m: &Model| crate::i18n::sort_key(tr_in(lang, m.name));
            assert!(all.windows(2).all(|w| key(w[0]) <= key(w[1])), "the list is not sorted by the name shown");
            for m in &all {
                assert_ne!(tr_in(lang, m.name), m.name, "{} has no name in this language", m.name);
            }
        }
    }

    #[test]
    fn sizes_are_readable() {
        assert_eq!(human_size(4_113_088), "4.1 MB");
        assert_eq!(human_size(12_404_677), "12.4 MB");
        assert_eq!(human_size(431_500), "432 KB");
        assert_eq!(human_size(0), "1 KB");
    }

    // Whether a path is absolute depends on the system the test runs on, so the Linux and
    // macOS rules are checked on those systems and the Windows rules on Windows.
    #[cfg(unix)]
    #[test]
    fn directories_on_linux_and_macos() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        // Linux
        let e = env(&[("HOME", "/home/aigerim")]);
        assert_eq!(data_dir_for(Os::Linux, &e), Some(PathBuf::from("/home/aigerim/.local/share/skrinchik")));
        assert_eq!(config_dir_for(Os::Linux, &e), Some(PathBuf::from("/home/aigerim/.config/skrinchik")));
        let e = env(&[("HOME", "/home/aigerim"), ("XDG_DATA_HOME", "/data"), ("XDG_CONFIG_HOME", "/conf")]);
        assert_eq!(data_dir_for(Os::Linux, &e), Some(PathBuf::from("/data/skrinchik")));
        assert_eq!(config_dir_for(Os::Linux, &e), Some(PathBuf::from("/conf/skrinchik")));
        // a relative XDG value is to be ignored
        let e = env(&[("HOME", "/home/aigerim"), ("XDG_DATA_HOME", "data")]);
        assert_eq!(data_dir_for(Os::Linux, &e), Some(PathBuf::from("/home/aigerim/.local/share/skrinchik")));
        // macOS
        let e = env(&[("HOME", "/Users/aigerim")]);
        assert_eq!(data_dir_for(Os::Mac, &e), Some(PathBuf::from("/Users/aigerim/Library/Application Support/Skrinchik")));
        assert_eq!(config_dir_for(Os::Mac, &e), data_dir_for(Os::Mac, &e));
        assert!(tessdata_dir().is_some());
    }

    #[test]
    fn no_directory_without_a_home() {
        let nothing = |_: &str| None;
        let relative = |_: &str| Some("somewhere".to_string());
        for os in [Os::Linux, Os::Mac, Os::Windows] {
            assert_eq!(data_dir_for(os, &nothing), None);
            assert_eq!(config_dir_for(os, &nothing), None);
            assert_eq!(data_dir_for(os, &relative), None);
            assert_eq!(config_dir_for(os, &relative), None);
        }
        assert_eq!(model_path(Path::new("tessdata"), "rus"), Path::new("tessdata").join("rus.traineddata"));
    }

    #[cfg(windows)]
    #[test]
    fn directories_on_windows() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        let e = env(&[("LOCALAPPDATA", r"C:\Users\aigerim\AppData\Local"), ("APPDATA", r"C:\Users\aigerim\AppData\Roaming")]);
        assert_eq!(data_dir_for(Os::Windows, &e), Some(PathBuf::from(r"C:\Users\aigerim\AppData\Local\Skrinchik")));
        assert_eq!(config_dir_for(Os::Windows, &e), Some(PathBuf::from(r"C:\Users\aigerim\AppData\Roaming\Skrinchik")));
        let e = env(&[("USERPROFILE", r"C:\Users\aigerim")]);
        assert_eq!(data_dir_for(Os::Windows, &e), Some(PathBuf::from(r"C:\Users\aigerim\AppData\Local\Skrinchik")));
        assert_eq!(config_dir_for(Os::Windows, &e), Some(PathBuf::from(r"C:\Users\aigerim\AppData\Roaming\Skrinchik")));
        assert!(tessdata_dir().is_some());
    }

    #[test]
    fn broken_files_are_not_taken_for_models() {
        let good = fake_model(3, 100);
        assert!(check_model_header(&good, good.len() as u64));
        // cut off inside the parts, inside the table, and to nothing
        assert!(!check_model_header(&good, 300));
        assert!(!check_model_header(&good[..100], 100));
        assert!(!check_model_header(&[], 0));
        // a web page, zeroes, noise
        let html = b"<!DOCTYPE html><html><head><title>Not Found</title></head><body>404</body></html>".repeat(8);
        assert!(!check_model_header(&html, html.len() as u64));
        assert!(!check_model_header(&[0u8; 400], 400));
        let noise: Vec<u8> = (0..400u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        assert!(!check_model_header(&noise, 400));
        // no parts at all, and parts out of order
        assert!(!check_model_header(&fake_model(0, 0), 196));
        let mut swapped = good.clone();
        let (a, b) = (swapped[4..12].to_vec(), swapped[12..20].to_vec());
        swapped[4..12].copy_from_slice(&b);
        swapped[12..20].copy_from_slice(&a);
        assert!(!check_model_header(&swapped, swapped.len() as u64));
    }

    #[test]
    fn installed_models_are_found_and_removed() {
        let dir = temp_dir("installed");
        assert!(installed_in(&dir).is_empty());
        assert!(installed_in(&dir.join("missing")).is_empty());
        std::fs::write(model_path(&dir, "rus"), fake_model(2, 50)).unwrap();
        std::fs::write(model_path(&dir, "eng"), fake_model(2, 50)).unwrap();
        std::fs::write(model_path(&dir, "kaz"), b"cut off").unwrap();
        std::fs::write(model_path(&dir, "notalanguage"), fake_model(2, 50)).unwrap();
        std::fs::write(dir.join("deu.123-0.part"), fake_model(2, 50)).unwrap();
        assert_eq!(installed_in(&dir), ["eng", "rus"]);
        remove_model(&dir, "eng").unwrap();
        remove_model(&dir, "eng").unwrap();
        assert_eq!(installed_in(&dir), ["rus"]);
        // leftovers: a fresh one is kept, then all of them go
        sweep_partial(&dir, Duration::from_secs(3600));
        assert!(dir.join("deu.123-0.part").exists());
        sweep_partial(&dir, Duration::ZERO);
        assert!(!dir.join("deu.123-0.part").exists());
        assert!(model_path(&dir, "rus").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn chosen_languages_survive_a_round_trip() {
        assert_eq!(parse_languages(&format_languages(&["rus", "eng"])), ["rus", "eng"]);
        assert_eq!(format_languages(&["rus", "eng"]), "ocr_languages = rus+eng\n");
        assert!(parse_languages(&format_languages(&[])).is_empty());
    }

    #[test]
    fn one_setting_changes_and_the_others_stay() {
        let text = "ocr_languages = rus+eng
hide_tray_icon = off
";
        let text = with_setting(text, "hide_tray_icon", "on");
        assert_eq!(setting_in(&text, "hide_tray_icon").as_deref(), Some("on"));
        assert_eq!(parse_languages(&text), ["rus", "eng"]);
        let text = with_setting(&text, "start_at_login", "off");
        assert_eq!(setting_in(&text, "start_at_login").as_deref(), Some("off"));
        assert_eq!(setting_in(&text, "hide_tray_icon").as_deref(), Some("on"));
        assert_eq!(setting_in(&text, "print_screen"), None);
        assert!(parse_languages("").is_empty());
        assert!(parse_languages("\u{0}\u{1}garbage\n===\nocr_languages").is_empty());
        assert_eq!(parse_languages("other = 1\nocr_languages = eng + xxx+../../etc+eng+ kaz \n"), ["eng", "kaz"]);
        // the last line wins
        assert_eq!(parse_languages("ocr_languages = eng\nocr_languages = rus\n"), ["rus"]);
    }

    #[test]
    fn git_checksum_is_right() {
        assert_eq!(blob_sha1(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
        assert_eq!(blob_sha1(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
    }

    #[test]
    fn download_saves_a_good_file() {
        let dir = temp_dir("dl-good");
        let body = fake_model(4, 30_000);
        let url = serve_once(http("200 OK", body.len(), &body));
        let progress = Progress::default();
        assert_eq!(download(&url, &dir, "rus", body.len() as u64, &blob_sha1(&body), &progress), Ok(()));
        assert_eq!(files_in(&dir), ["rus.traineddata"]);
        assert_eq!(std::fs::read(model_path(&dir, "rus")).unwrap(), body);
        assert_eq!(progress.done.load(Ordering::Relaxed), body.len() as u64);
        assert_eq!(installed_in(&dir), ["rus"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn download_failures_leave_nothing_behind() {
        let dir = temp_dir("dl-bad");
        let body = fake_model(4, 30_000);
        let (len, sum) = (body.len() as u64, blob_sha1(&body));
        let get = |url: &str| download(url, &dir, "rus", len, &sum, &Progress::default());

        // the server has no such file
        let page = b"<html>Not Found</html>";
        assert_eq!(get(&serve_once(http("404 Not Found", page.len(), page))), Err(DownloadError::Status(404)));
        assert_eq!(get(&serve_once(http("503 Service Unavailable", 0, b""))), Err(DownloadError::Status(503)));
        // the connection drops half way
        assert!(matches!(get(&serve_once(http("200 OK", body.len(), &body[..body.len() / 2]))), Err(DownloadError::Network(_))));
        // right length, wrong contents
        let mut bad = body.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(get(&serve_once(http("200 OK", bad.len(), &bad))), Err(DownloadError::Damaged));
        // an error page served as if it were the file
        let html = b"<html>Sign in to continue</html>".repeat(100);
        assert!(matches!(get(&serve_once(http("200 OK", html.len(), &html))), Err(DownloadError::Network(_) | DownloadError::Damaged)));
        // more data than the model has
        let mut long = body.clone();
        long.extend_from_slice(&[0u8; 5000]);
        assert_eq!(get(&serve_once(http("200 OK", long.len(), &long))), Err(DownloadError::Damaged));
        // nobody is listening
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(matches!(get(&format!("http://127.0.0.1:{port}/rus.traineddata")), Err(DownloadError::Network(_))));
        // cancelled by the user
        let cancelled = Progress::default();
        cancelled.cancel.store(true, Ordering::Relaxed);
        assert_eq!(download(&serve_once(http("200 OK", body.len(), &body)), &dir, "rus", len, &sum, &cancelled), Err(DownloadError::Cancelled));

        assert!(files_in(&dir).is_empty(), "left behind: {:?}", files_in(&dir));
        // a failed download does not take away a model that was already there
        std::fs::write(model_path(&dir, "rus"), &body).unwrap();
        assert_eq!(get(&serve_once(http("404 Not Found", 0, b""))), Err(DownloadError::Status(404)));
        assert_eq!(files_in(&dir), ["rus.traineddata"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_failure_has_a_message() {
        for e in [DownloadError::Network("x".into()), DownloadError::Status(404), DownloadError::Damaged, DownloadError::Disk("full".into()), DownloadError::Cancelled] {
            assert!(!e.message().is_empty());
        }
    }
}
