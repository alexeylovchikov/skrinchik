//! Looking for a newer version: the latest release of the program's repository on GitHub, read
//! without signing in, compared with the running version, and the installer among its files
//! that suits this computer. On Windows, when the program was installed from the MSI, the new
//! MSI is downloaded and checked against the release's SHA256SUMS.txt, and a PowerShell script
//! that Windows lets run as administrator (the UAC window) waits for Skrinchik to close,
//! installs the MSI without questions and starts Skrinchik again. On RHEL and the like, when
//! the program was installed from the RPM, the new RPM is downloaded and checked the same way
//! and installed with dnf through pkexec (the system asks for the password); then the program
//! is restarted. Elsewhere the release page is opened in the browser.

use crate::i18n::{tr, trf};
use crate::json::Json;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The repository the releases are published in.
pub const REPO: &str = "alexeylovchikov/skrinchik";
pub const API: &str = "https://api.github.com";
/// Not more often than this when the program looks by itself.
pub const EVERY_SECS: i64 = 24 * 3600;
/// No package of the program is anywhere near this large: a download that goes on is given up.
const MAX_PACKAGE: u64 = 400 * 1024 * 1024;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Release {
    /// "0.4.5"
    pub version: String,
    /// The page of the release.
    pub url: String,
    /// The description of the release (Markdown).
    pub body: String,
    /// The files of the release: the name and where to download it from.
    pub assets: Vec<(String, String)>,
}

/// "v0.4.10" or "0.4.10" as numbers.
pub fn version_of(tag: &str) -> Option<[u32; 3]> {
    let t = tag.trim();
    let mut parts = t.strip_prefix('v').unwrap_or(t).split('.');
    let v = [parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?];
    parts.next().is_none().then_some(v)
}

/// Whether `latest` is a later version than `current` (false when either is not a version).
pub fn newer(latest: &str, current: &str) -> bool {
    matches!((version_of(latest), version_of(current)), (Some(a), Some(b)) if a > b)
}

/// Only addresses inside the program's own repository are opened.
fn ours(url: &str) -> bool {
    url.starts_with(&format!("https://github.com/{REPO}/"))
}

fn text(j: &Json, key: &str) -> String {
    j.get(key).map(|v| v.str().to_string()).unwrap_or_default()
}

/// The release in GitHub's answer; None when it names no version or leads somewhere else.
pub fn release_from(j: &Json) -> Option<Release> {
    let tag = text(j, "tag_name");
    version_of(&tag)?;
    let url = text(j, "html_url");
    if !ours(&url) || matches!(j.get("draft"), Some(Json::Bool(true))) || matches!(j.get("prerelease"), Some(Json::Bool(true))) {
        return None;
    }
    let assets = j
        .get("assets")
        .map(|a| a.items())
        .unwrap_or_default()
        .iter()
        .map(|a| (text(a, "name"), text(a, "browser_download_url")))
        .filter(|(name, url)| !name.is_empty() && ours(url))
        .collect();
    Some(Release { version: tag.trim().trim_start_matches('v').to_string(), url, body: text(j, "body"), assets })
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_resolve(Some(Duration::from_secs(20)))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        // a connection that goes quiet is given up on; a slow one that keeps coming is not
        .timeout_per_read(Some(Duration::from_secs(30)))
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build();
    config.into()
}

/// What went wrong with a request, in words for the window.
fn net_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(403 | 429) => tr("GitHub answers too many requests from this network for now; try later").into(),
        ureq::Error::StatusCode(404) => tr("no release is published yet").into(),
        ureq::Error::StatusCode(c) => trf("the server answered {}", &[&c]),
        other => other.to_string(),
    }
}

/// Ask GitHub for the latest release. No token is sent: the repository is public.
pub fn fetch(api: &str) -> Result<Release, String> {
    let mut response = agent()
        .get(format!("{api}/repos/{REPO}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", "Skrinchik")
        .call()
        .map_err(net_error)?;
    let mut answer = String::new();
    response.body_mut().as_reader().take(4 * 1024 * 1024).read_to_string(&mut answer).map_err(|e| e.to_string())?;
    crate::json::parse(&answer).as_ref().and_then(release_from).ok_or_else(|| tr("the answer names no release of Skrinchik").to_string())
}

/// How the running program was installed, as far as it can be told.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pack {
    Msi,
    /// An RPM of this major version of RHEL and the like.
    Rpm(u32),
    /// Built from the sources, unpacked from the zip, another system: the release page is shown.
    Unknown,
}

/// The RPM this system takes, from its `/etc/os-release`: RHEL 9 or 10 and the systems built
/// like them; any other system has none.
pub fn linux_pack(os_release: &str) -> Pack {
    let field = |key: &str| {
        os_release
            .lines()
            .find_map(|l| l.strip_prefix(key).and_then(|v| v.strip_prefix('=')))
            .map(|v| v.trim().trim_matches('"').to_lowercase())
            .unwrap_or_default()
    };
    let (id, like, version) = (field("ID"), field("ID_LIKE"), field("VERSION_ID"));
    let family: Vec<&str> = std::iter::once(id.as_str()).chain(like.split_whitespace()).collect();
    // Fedora names "rhel" nowhere and has other version numbers; openSUSE has RPMs of its own
    if family.iter().any(|f| matches!(*f, "rhel" | "centos")) {
        if let Some(major @ (9 | 10)) = version.split('.').next().and_then(|m| m.parse().ok()) {
            return Pack::Rpm(major);
        }
    }
    Pack::Unknown
}

/// The installer puts the program under Program Files; the zip is unpacked anywhere.
pub fn installed_by_msi(exe: &str, program_dirs: &[String]) -> bool {
    let exe = exe.to_lowercase();
    program_dirs.iter().map(|d| d.to_lowercase()).any(|d| !d.is_empty() && exe.starts_with(&format!("{}\\", d.trim_end_matches('\\'))))
}

/// How this program was installed.
pub fn pack() -> Pack {
    let exe = std::env::current_exe().unwrap_or_default();
    if cfg!(all(windows, target_arch = "x86_64")) {
        let dirs: Vec<String> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].iter().filter_map(|v| std::env::var(v).ok()).collect();
        return if installed_by_msi(&exe.to_string_lossy(), &dirs) { Pack::Msi } else { Pack::Unknown };
    }
    // a package installs into /usr; an AppImage or a build of one's own is anywhere else
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) || std::env::var_os("APPIMAGE").is_some() || !exe.starts_with("/usr/bin") {
        return Pack::Unknown;
    }
    linux_pack(&std::fs::read_to_string("/etc/os-release").unwrap_or_default())
}

/// A program on PATH.
fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

/// Whether the program can install an update by itself here.
pub fn can_install(pack: Pack) -> bool {
    match pack {
        Pack::Msi => cfg!(windows),
        Pack::Rpm(_) => cfg!(target_os = "linux") && on_path("pkexec") && on_path("dnf"),
        Pack::Unknown => false,
    }
}

/// The command that installs the downloaded RPM with the system's own tool, without questions;
/// the password is asked by the system (pkexec). The MSI goes another way, see `hand_over`.
pub fn install_command(pack: Pack, file: &Path) -> Option<Vec<String>> {
    match pack {
        Pack::Rpm(_) => Some(vec!["pkexec".into(), "dnf".into(), "install".into(), "-y".into(), file.display().to_string()]),
        _ => None,
    }
}

/// What pkexec's and dnf's way of ending means.
pub fn install_error(code: Option<i32>, stderr: &str) -> String {
    match code {
        // pkexec: the password window was closed, or the user may not do this
        Some(126) => tr("the installation was cancelled").into(),
        Some(127) => tr("the system did not allow the installation").into(),
        _ => {
            let lines: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            let tail = lines[lines.len().saturating_sub(3)..].join(" ");
            if tail.is_empty() { trf("dnf ended with code {}", &[&code.unwrap_or(-1)]) } else { tail }
        }
    }
}

/// The program's own file, to start it again after an update: Linux names a running file that
/// was replaced "… (deleted)".
pub fn own_file() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?;
    let t = p.to_string_lossy();
    Some(t.strip_suffix(" (deleted)").map(PathBuf::from).unwrap_or_else(|| p.clone()))
}

/// The list of checksums published with every release.
pub const SUMS: &str = "SHA256SUMS.txt";

/// The checksum of `name` in a SHA256SUMS.txt ("<hash>  <name>" or "<hash> *<name>").
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.trim().split_once(char::is_whitespace)?;
        let file = file.trim_start().trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
    })
}

/// A step of installing an update, as the window shows it.
#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    /// How many bytes have come.
    Downloading(u64),
    Checking,
    /// The UAC window of Windows is waiting for an answer; on RHEL, pkexec waits for the
    /// password, then dnf works.
    Installing,
    /// RHEL: the new version is installed; the program is to be started again.
    Done,
    /// The script runs as administrator and waits for Skrinchik to close; it installs the MSI
    /// and starts Skrinchik again.
    HandedOver,
    Failed(String),
}

/// A file name that is safe to put in a folder: what release files are called.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// The folder the update is downloaded to: the user's own, not a shared temporary one.
fn download_dir() -> Option<PathBuf> {
    let abs = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    if cfg!(windows) {
        return Some(abs("LOCALAPPDATA")?.join("Skrinchik").join("update"));
    }
    Some(abs("XDG_CACHE_HOME").or_else(|| abs("HOME").map(|h| h.join(".cache")))?.join("skrinchik").join("update"))
}

/// SHA-256, for checking a downloaded package against the release's list of checksums.
pub struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    filled: usize,
    len: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Sha256 { state: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19], block: [0; 64], filled: 0, len: 0 }
    }
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
        0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
        0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    fn compress(&mut self) {
        let mut w = [0u32; 64];
        for (i, word) in self.block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(Self::K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            (h, g, f, e, d, c, b, a) = (g, f, e, d.wrapping_add(t1), c, b, a, t1.wrapping_add(t2));
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u64;
        while !data.is_empty() {
            let n = (64 - self.filled).min(data.len());
            self.block[self.filled..self.filled + n].copy_from_slice(&data[..n]);
            self.filled += n;
            data = &data[n..];
            if self.filled == 64 {
                self.compress();
                self.filled = 0;
            }
        }
    }

    pub fn hex(mut self) -> String {
        let bits = self.len * 8;
        self.update(&[0x80]);
        while self.filled != 56 {
            self.update(&[0]);
        }
        self.update(&bits.to_be_bytes());
        self.state.iter().map(|w| format!("{w:08x}")).collect()
    }
}

/// Download `url` into `dest`, telling how much has come, and give the file's SHA-256.
fn download(url: &str, dest: &Path, coming: &dyn Fn(u64)) -> Result<String, String> {
    let mut response = agent().get(url).header("User-Agent", "Skrinchik").call().map_err(net_error)?;
    let mut body = response.body_mut().as_reader();
    let mut file = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut sum = Sha256::default();
    let mut got = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        };
        got += n as u64;
        if got > MAX_PACKAGE {
            return Err(tr("the download is larger than any package of the program").into());
        }
        sum.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        coming(got);
    }
    file.sync_all().map_err(|e| e.to_string())?;
    Ok(sum.hex())
}

/// A small text file of a release.
fn text_at(url: &str) -> Result<String, String> {
    let mut response = agent().get(url).header("User-Agent", "Skrinchik").call().map_err(net_error)?;
    let mut out = String::new();
    response.body_mut().as_reader().take(1024 * 1024).read_to_string(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// A console program is started without a console window flashing up.
fn no_console(c: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        c.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = c;
}

/// A text for PowerShell, in single quotes (where only a quote itself needs doubling).
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The script that installs the MSI as administrator: wait for this window (`pid`) to close,
/// stop what else of the program still runs from the same file (the process in the tray, which
/// has no window to close) so that the file is free, install without questions, write
/// msiexec's code to `result`, and start the program again through Explorer, which starts it
/// as the user, not as administrator.
pub fn msi_script(msi: &Path, log: &Path, result: &Path, exe: &Path, pid: u32) -> String {
    let args = format!("/i \"{}\" /qn /norestart /l*v \"{}\"", msi.display(), log.display());
    format!(
        "$ErrorActionPreference = 'SilentlyContinue'\r\n\
         Wait-Process -Id {pid} -Timeout 120\r\n\
         Stop-Process -Id {pid} -Force\r\n\
         Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -eq {} }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force }}\r\n\
         Start-Sleep -Milliseconds 500\r\n\
         $p = Start-Process -FilePath 'msiexec.exe' -ArgumentList {} -Wait -PassThru\r\n\
         Set-Content -LiteralPath {} -Value $p.ExitCode\r\n\
         Start-Process -FilePath 'explorer.exe' -ArgumentList {}\r\n",
        ps_quote(&exe.display().to_string()),
        ps_quote(&args),
        ps_quote(&result.display().to_string()),
        ps_quote(&format!("\"{}\"", exe.display())),
    )
}

/// The command that starts the script as administrator: Windows shows its UAC window, and a
/// "no" there ends the command with 1223 (ERROR_CANCELLED).
pub fn elevate_command(script: &Path) -> Vec<String> {
    let inner = format!("-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"", script.display());
    let cmd = format!("try {{ Start-Process -FilePath 'powershell.exe' -Verb RunAs -WindowStyle Hidden -ErrorAction Stop -ArgumentList {} ; exit 0 }} catch {{ exit 1223 }}", ps_quote(&inner));
    ["powershell.exe", "-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &cmd].iter().map(|s| s.to_string()).collect()
}

/// The command that counts the other windows of the program: every screenshot opens in a
/// process of its own, and the installer would close them with whatever is in them. The
/// process in the tray is not counted: it holds nothing to lose.
pub fn other_windows_command(exe: &Path, pid: u32) -> Vec<String> {
    let cmd = format!(
        "@(Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -eq {} -and $_.ProcessId -ne {pid} -and $_.CommandLine -notlike '*--background*' }}).Count",
        ps_quote(&exe.display().to_string())
    );
    ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", &cmd].iter().map(|s| s.to_string()).collect()
}

fn other_windows(exe: &Path) -> Result<u32, String> {
    let cmd = other_windows_command(exe, std::process::id());
    let mut c = std::process::Command::new(&cmd[0]);
    no_console(&mut c);
    let out = c.args(&cmd[1..]).output().map_err(|e| trf("could not run PowerShell: {}", &[&e]))?;
    String::from_utf8_lossy(&out.stdout).trim().parse().map_err(|_| tr("could not tell whether other Skrinchik windows are open").to_string())
}

/// Where the script leaves msiexec's code and its log.
fn msi_result_files() -> Option<(PathBuf, PathBuf)> {
    let dir = download_dir()?;
    Some((dir.join("install-result.txt"), dir.join("install.log")))
}

/// What msiexec's code, as the script wrote it down, says: None when the update went in (0 is
/// done, 3010 is done and asks for a restart of Windows).
pub fn failed_code(text: &str) -> Option<i32> {
    let code: i32 = text.trim().trim_start_matches('\u{feff}').parse().ok()?;
    (code != 0 && code != 3010).then_some(code)
}

/// What the last update by the script ended with, once: msiexec's code and its log, when it
/// did not install.
pub fn take_failed_msi() -> Option<(i32, PathBuf)> {
    let (result, log) = msi_result_files()?;
    let text = std::fs::read_to_string(&result).ok()?;
    let _ = std::fs::remove_file(&result);
    failed_code(&text).map(|code| (code, log))
}

/// Windows: write the script next to the MSI and have it run as administrator.
fn hand_over(msi: &Path, step: &dyn Fn(Step)) {
    let (Some((result, log)), Ok(exe)) = (msi_result_files(), std::env::current_exe()) else {
        return step(Step::Failed(tr("no folder to download to").into()));
    };
    match other_windows(&exe) {
        Ok(0) => {}
        Ok(_) => return step(Step::Failed(tr("other Skrinchik windows are open; close them first").into())),
        Err(e) => return step(Step::Failed(e)),
    }
    let _ = std::fs::remove_file(&result);
    let script = msi.with_file_name("install-update.ps1");
    // with a byte order mark, so Windows PowerShell reads a path with letters other than
    // English ones right
    let text = format!("\u{feff}{}", msi_script(msi, &log, &result, &exe, std::process::id()));
    if let Err(e) = std::fs::write(&script, text) {
        return step(Step::Failed(e.to_string()));
    }
    step(Step::Installing);
    let cmd = elevate_command(&script);
    let mut c = std::process::Command::new(&cmd[0]);
    no_console(&mut c);
    match c.args(&cmd[1..]).output() {
        Ok(out) if out.status.success() => step(Step::HandedOver),
        Ok(out) if out.status.code() == Some(1223) => step(Step::Failed(tr("the installation was cancelled").into())),
        Ok(out) => step(Step::Failed(trf("PowerShell ended with code {}", &[&out.status.code().unwrap_or(-1)]))),
        Err(e) => step(Step::Failed(trf("could not run PowerShell: {}", &[&e]))),
    }
}

/// Download the package of `r` for `pack` and check it against SHA256SUMS.txt: the file ready
/// to install.
pub fn prepare(r: &Release, pack: Pack, step: &dyn Fn(Step)) -> Result<PathBuf, String> {
    let (Some((name, url)), Some((_, sums_url))) = (r.asset_for(pack), r.assets.iter().find(|(n, _)| n == SUMS)) else {
        return Err(tr("the release has no package or no checksums for this system").into());
    };
    if !plain_name(name) {
        return Err(tr("the package has an unexpected name").into());
    }
    let dir = download_dir().ok_or(tr("no folder to download to"))?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    step(Step::Downloading(0));
    let file = dir.join(name);
    let _ = std::fs::remove_file(&file);
    let got = download(url, &file, &|n| step(Step::Downloading(n)));
    step(Step::Checking);
    let checked = got.and_then(|sum| {
        let want = sum_for(&text_at(sums_url)?, name).ok_or(tr("SHA256SUMS.txt does not list the package"))?;
        if sum == want { Ok(()) } else { Err(tr("the downloaded package does not match its checksum").to_string()) }
    });
    if let Err(e) = checked {
        let _ = std::fs::remove_file(&file);
        return Err(e);
    }
    Ok(file)
}

/// Download the package, check it and hand it to the installer. Every step is told through
/// `step`. Runs on a thread.
pub fn install(r: &Release, pack: Pack, step: &dyn Fn(Step)) {
    if !can_install(pack) {
        return step(Step::Failed(tr("this system has no installer for it").into()));
    }
    let file = match prepare(r, pack, step) {
        Ok(file) => file,
        Err(e) => return step(Step::Failed(e)),
    };
    if pack == Pack::Msi {
        return hand_over(&file, step);
    }
    let Some(cmd) = install_command(pack, &file) else { return step(Step::Failed(tr("this system has no installer for it").into())) };
    step(Step::Installing);
    match std::process::Command::new(&cmd[0]).args(&cmd[1..]).output() {
        Ok(out) if out.status.success() => {
            let _ = std::fs::remove_file(&file);
            step(Step::Done)
        }
        Ok(out) => step(Step::Failed(install_error(out.status.code(), &String::from_utf8_lossy(&out.stderr)))),
        Err(e) => step(Step::Failed(trf("could not run pkexec: {}", &[&e]))),
    }
}

impl Release {
    /// The file of the release for a way of installing: found by how its name ends.
    pub fn asset_for(&self, pack: Pack) -> Option<&(String, String)> {
        let ending = match pack {
            Pack::Msi => "-windows-x64.msi".to_string(),
            Pack::Rpm(el) => format!(".el{el}.x86_64.rpm"),
            Pack::Unknown => return None,
        };
        self.assets.iter().find(|(name, _)| name.ends_with(&ending))
    }

    /// What is new, out of the description: the part after its "What's new" heading (the table
    /// of downloads before it is of no use in a window); all of it when there is no such heading.
    pub fn notes(&self) -> &str {
        let mut at = 0;
        for line in self.body.split_inclusive('\n') {
            at += line.len();
            let t = line.trim().to_lowercase();
            if t.starts_with("## ") && t.contains("what") && t.contains("new") {
                return &self.body[at..];
            }
        }
        &self.body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against the real releases on GitHub (run by hand: cargo test -- --ignored real_release).
    #[test]
    #[ignore]
    fn downloads_and_checks_a_real_release() {
        let r = fetch(API).unwrap();
        let f = prepare(&r, Pack::Msi, &|s| eprintln!("{s:?}")).unwrap();
        assert!(f.is_file() && std::fs::metadata(&f).unwrap().len() > 1_000_000);
        let _ = std::fs::remove_file(f);
    }

    #[test]
    fn sha256_is_right() {
        let sum = |parts: &[&[u8]]| {
            let mut s = Sha256::default();
            parts.iter().for_each(|p| s.update(p));
            s.hex()
        };
        assert_eq!(sum(&[]), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sum(&[b"abc"]), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // across the end of a block, in one piece and in several
        let long = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(sum(&[long]), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        assert_eq!(sum(&[&long[..5], &long[5..40], &long[40..]]), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        let million = vec![b'a'; 1_000_000];
        assert_eq!(sum(&[&million]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn finds_the_checksum_of_a_package() {
        let sums = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0  skrinchik-0.3.0-windows-x64.msi\nABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789 *skrinchik-0.3.0-windows-x64.zip\n";
        assert_eq!(sum_for(sums, "skrinchik-0.3.0-windows-x64.msi").as_deref(), Some("0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0"));
        assert_eq!(sum_for(sums, "skrinchik-0.3.0-windows-x64.zip").as_deref(), Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"));
        assert_eq!(sum_for(sums, "skrinchik-0.3.1-windows-x64.msi"), None);
        assert_eq!(sum_for("short  a.msi", "a.msi"), None);
        assert!(plain_name("skrinchik-0.3.0-windows-x64.msi") && !plain_name("../x.msi") && !plain_name(".msi") && !plain_name("a b.msi"));
        assert!(!can_install(Pack::Unknown));
        assert_eq!(can_install(Pack::Msi), cfg!(windows));
    }

    #[test]
    fn knows_a_program_installed_from_the_msi() {
        let dirs = [r"C:\Program Files".to_string(), r"C:\Program Files (x86)".to_string(), String::new()];
        assert!(installed_by_msi(r"C:\Program Files\Skrinchik\skrinchik.exe", &dirs));
        assert!(installed_by_msi(r"c:\program files\skrinchik\skrinchik.exe", &dirs));
        // unpacked from the zip, or in a folder that only begins the same way
        assert!(!installed_by_msi(r"C:\Users\ivan\Downloads\skrinchik\skrinchik.exe", &dirs));
        assert!(!installed_by_msi(r"C:\Program Files Old\Skrinchik\skrinchik.exe", &dirs));
        assert!(!installed_by_msi(r"C:\Program Files\Skrinchik\skrinchik.exe", &[]));
    }

    #[test]
    fn installs_the_msi_as_administrator_after_the_program_closes() {
        let dir = r"C:\Users\O'Neil Иванов\AppData\Local\Skrinchik\update";
        let at = |name: &str| format!("{dir}\\{name}");
        let s = msi_script(Path::new(&at("skrinchik-0.3.0-windows-x64.msi")), Path::new(&at("install.log")), Path::new(&at("install-result.txt")), Path::new(r"C:\Program Files\Skrinchik\skrinchik.exe"), 4242);
        let lines: Vec<&str> = s.lines().collect();
        // waits for the window, frees the program file of the process in the tray, installs
        // without questions and with a log, keeps the code, starts the program again as the user
        assert_eq!(lines[1], "Wait-Process -Id 4242 -Timeout 120");
        assert_eq!(lines[3], r"Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -eq 'C:\Program Files\Skrinchik\skrinchik.exe' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }");
        assert_eq!(
            lines[5],
            r#"$p = Start-Process -FilePath 'msiexec.exe' -ArgumentList '/i "C:\Users\O''Neil Иванов\AppData\Local\Skrinchik\update\skrinchik-0.3.0-windows-x64.msi" /qn /norestart /l*v "C:\Users\O''Neil Иванов\AppData\Local\Skrinchik\update\install.log"' -Wait -PassThru"#
        );
        assert_eq!(lines[6], r#"Set-Content -LiteralPath 'C:\Users\O''Neil Иванов\AppData\Local\Skrinchik\update\install-result.txt' -Value $p.ExitCode"#);
        assert_eq!(lines[7], r#"Start-Process -FilePath 'explorer.exe' -ArgumentList '"C:\Program Files\Skrinchik\skrinchik.exe"'"#);
        assert_eq!(lines.len(), 8);
        let c = elevate_command(Path::new(&at("install-update.ps1")));
        assert_eq!(&c[..6], ["powershell.exe", "-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command"]);
        assert!(c[6].contains("-Verb RunAs") && c[6].contains(r#"-File "C:\Users\O''Neil Иванов\AppData\Local\Skrinchik\update\install-update.ps1""#) && c[6].ends_with("catch { exit 1223 }"), "{}", c[6]);
        // the other windows are counted without this one and without the process in the tray
        let c = other_windows_command(Path::new(r"C:\Program Files\Skrinchik\skrinchik.exe"), 4242);
        assert_eq!(c.last().unwrap(), r"@(Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -eq 'C:\Program Files\Skrinchik\skrinchik.exe' -and $_.ProcessId -ne 4242 -and $_.CommandLine -notlike '*--background*' }).Count");
        // what the script leaves behind
        assert_eq!((failed_code("0\r\n"), failed_code("\u{feff}3010"), failed_code("1603\r\n"), failed_code("")), (None, None, Some(1603), None));
    }

    #[test]
    fn installs_the_rpm_with_dnf_on_rhel() {
        // RHEL and the systems built like it, by their os-release; others have no RPM of ours
        assert_eq!(linux_pack("NAME=\"AlmaLinux\"\nVERSION_ID=\"10.1\"\nID=\"almalinux\"\nID_LIKE=\"rhel centos fedora\"\n"), Pack::Rpm(10));
        assert_eq!(linux_pack("ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\nVERSION_ID=\"9.5\"\n"), Pack::Rpm(9));
        assert_eq!(linux_pack("ID=\"rhel\"\nVERSION_ID=\"10.0\"\n"), Pack::Rpm(10));
        assert_eq!(linux_pack("ID=rhel\nVERSION_ID=8.10\n"), Pack::Unknown);
        assert_eq!(linux_pack("ID=fedora\nVERSION_ID=43\n"), Pack::Unknown);
        assert_eq!(linux_pack("ID=ubuntu\nID_LIKE=debian\nVERSION_ID=\"24.04\"\n"), Pack::Unknown);
        assert_eq!(linux_pack(""), Pack::Unknown);
        // without questions, the password asked by the system
        let f = Path::new("/home/u/.cache/skrinchik/update/skrinchik-0.7.0-1.el10.x86_64.rpm");
        assert_eq!(install_command(Pack::Rpm(10), f).unwrap(), ["pkexec", "dnf", "install", "-y", "/home/u/.cache/skrinchik/update/skrinchik-0.7.0-1.el10.x86_64.rpm"]);
        assert_eq!(install_command(Pack::Msi, f), None);
        assert_eq!(install_command(Pack::Unknown, f), None);
        // what pkexec and dnf ended with
        assert_eq!(install_error(Some(126), ""), "the installation was cancelled");
        assert_eq!(install_error(Some(127), ""), "the system did not allow the installation");
        assert_eq!(install_error(Some(1), "\nError: one\n  two \nthree\nfour\n"), "two three four");
        assert_eq!(install_error(Some(1), ""), "dnf ended with code 1");
    }

    #[test]
    fn compares_versions_as_numbers() {
        assert_eq!(version_of("v0.4.10"), Some([0, 4, 10]));
        assert_eq!(version_of(" 1.2.3\n"), Some([1, 2, 3]));
        for bad in ["", "v1.2", "1.2.3.4", "1.2.x", "nightly", "v1.2.3-rc1"] {
            assert_eq!(version_of(bad), None, "{bad}");
        }
        assert!(newer("v0.4.10", "0.4.9"));
        assert!(newer("0.5.0", "0.4.99"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(!newer("0.4.4", "0.4.4"));
        assert!(!newer("0.4.3", "0.4.4"));
        assert!(!newer("latest", "0.4.4"));
    }

    const ANSWER: &str = r###"{"url":"https://api.github.com/repos/alexeylovchikov/skrinchik/releases/1","html_url":"https://github.com/alexeylovchikov/skrinchik/releases/tag/v0.3.0",
        "tag_name":"v0.3.0","name":"Skrinchik 0.3.0","draft":false,"prerelease":false,
        "assets":[
          {"name":"SHA256SUMS.txt","browser_download_url":"https://github.com/alexeylovchikov/skrinchik/releases/download/v0.3.0/SHA256SUMS.txt"},
          {"name":"skrinchik-0.3.0-windows-x64.msi","browser_download_url":"https://github.com/alexeylovchikov/skrinchik/releases/download/v0.3.0/skrinchik-0.3.0-windows-x64.msi"},
          {"name":"skrinchik-0.3.0-windows-x64.zip","browser_download_url":"https://github.com/alexeylovchikov/skrinchik/releases/download/v0.3.0/skrinchik-0.3.0-windows-x64.zip"},
          {"name":"skrinchik-0.3.0-1.el10.x86_64.rpm","browser_download_url":"https://github.com/alexeylovchikov/skrinchik/releases/download/v0.3.0/skrinchik-0.3.0-1.el10.x86_64.rpm"},
          {"name":"skrinchik-0.3.0-1.el9.x86_64.rpm","browser_download_url":"https://github.com/alexeylovchikov/skrinchik/releases/download/v0.3.0/skrinchik-0.3.0-1.el9.x86_64.rpm"},
          {"name":"elsewhere.msi","browser_download_url":"https://example.com/elsewhere-windows-x64.msi"}],
        "body":"## Downloads\n\n| File | For |\n|---|---|\n| `a.msi` | Windows |\n\n## What's new\n\n### New\n- **Updates**: found and installed.\n\n### Fixed\n- A thing.\n"}"###;

    #[test]
    fn reads_a_release_and_picks_the_file() {
        let r = release_from(&crate::json::parse(ANSWER).unwrap()).unwrap();
        assert_eq!((r.version.as_str(), r.url.as_str(), r.assets.len()), ("0.3.0", "https://github.com/alexeylovchikov/skrinchik/releases/tag/v0.3.0", 5));
        assert_eq!(r.asset_for(Pack::Msi).map(|a| a.0.as_str()), Some("skrinchik-0.3.0-windows-x64.msi"));
        assert_eq!(r.asset_for(Pack::Rpm(10)).map(|a| a.0.as_str()), Some("skrinchik-0.3.0-1.el10.x86_64.rpm"));
        assert_eq!(r.asset_for(Pack::Rpm(9)).map(|a| a.0.as_str()), Some("skrinchik-0.3.0-1.el9.x86_64.rpm"));
        assert_eq!(r.asset_for(Pack::Rpm(8)), None);
        assert_eq!(r.asset_for(Pack::Unknown), None);
        assert!(r.asset_for(Pack::Msi).unwrap().1.starts_with("https://github.com/alexeylovchikov/skrinchik/releases/download/"));
        assert_eq!(r.notes(), "\n### New\n- **Updates**: found and installed.\n\n### Fixed\n- A thing.\n");
        assert_eq!(Release { body: "Just text.".into(), ..Default::default() }.notes(), "Just text.");
    }

    #[test]
    fn refuses_what_is_not_a_release_of_the_program() {
        let j = |s: &str| crate::json::parse(s).unwrap();
        // somebody else's page, a draft, a pre-release, a tag that is not a version
        assert_eq!(release_from(&j(r#"{"tag_name":"v9.9.9","html_url":"https://github.com/someone/else/releases/tag/v9.9.9"}"#)), None);
        assert_eq!(release_from(&j(r#"{"tag_name":"v9.9.9","draft":true,"html_url":"https://github.com/alexeylovchikov/skrinchik/releases/tag/v9.9.9"}"#)), None);
        assert_eq!(release_from(&j(r#"{"tag_name":"v9.9.9","prerelease":true,"html_url":"https://github.com/alexeylovchikov/skrinchik/releases/tag/v9.9.9"}"#)), None);
        assert_eq!(release_from(&j(r#"{"tag_name":"nightly","html_url":"https://github.com/alexeylovchikov/skrinchik/releases/tag/nightly"}"#)), None);
        assert_eq!(release_from(&j(r#"{"message":"Not Found"}"#)), None);
    }

    /// A server on this computer that gives one answer, and what it was asked.
    fn serve(status: &'static str, body: String) -> (String, std::thread::JoinHandle<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", l.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            let _ = s.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
            String::from_utf8_lossy(&got).to_string()
        });
        (api, server)
    }

    #[test]
    fn asks_the_server_for_the_latest_release() {
        let (api, server) = serve("200 OK", ANSWER.replace('\n', " "));
        let r = fetch(&api).unwrap();
        assert_eq!(r.version, "0.3.0");
        let got = server.join().unwrap();
        assert!(got.starts_with("GET /repos/alexeylovchikov/skrinchik/releases/latest HTTP/1.1\r\n"), "{got}");
        // asked without signing in
        assert!(!got.to_lowercase().contains("authorization:"), "{got}");
        // no release yet, and a network GitHub has had enough of
        let (api, server) = serve("404 Not Found", "{\"message\":\"Not Found\"}".into());
        assert_eq!(fetch(&api), Err("no release is published yet".into()));
        server.join().unwrap();
        let (api, server) = serve("403 Forbidden", "{}".into());
        assert!(fetch(&api).unwrap_err().contains("too many requests"));
        server.join().unwrap();
    }

    #[test]
    fn a_download_is_written_whole_with_its_checksum() {
        let (api, server) = serve("200 OK", "abc".into());
        let dir = std::env::temp_dir().join(format!("skrinchik-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.bin");
        let seen = std::cell::Cell::new(0);
        let sum = download(&format!("{api}/a.bin"), &file, &|n| seen.set(n)).unwrap();
        server.join().unwrap();
        assert_eq!(sum, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!((std::fs::read(&file).unwrap(), seen.get()), (b"abc".to_vec(), 3));
        let _ = std::fs::remove_dir_all(dir);
    }
}
