//! One window for the whole program: when it is started while a window of it is open, it
//! hands what it was started for (a screenshot, a file to open, or only to be shown) to that
//! window and ends, unless the user asked in Preferences for a window each time.
//!
//! The open window listens on a port of this computer only (127.0.0.1), and writes the port
//! with a secret made up for it into the file `instance` in the program's data folder, which
//! only the user can read. A program that is started reads the file, connects, says the
//! secret and what it wants, and waits for the window to say whether it took it on. A window
//! that is busy (recording the screen, counting down to a screenshot, writing a recording)
//! says no, and so does no answer in time: the program then opens a window of its own, as it
//! does when no window answers at all.
//!
//! A window that records the screen also writes its port and secret, with its process
//! number, into the file `recording`, for as long as the recording goes on: the tray icon
//! shows the recording from it and asks that very window to stop it. On Unix the window also
//! holds a lock on that file while it records. Inside a Flatpak the lock is what tells that
//! the window still runs: every start of a Flatpak has its own process numbers, so the number
//! in the file means nothing to the tray, which runs in a sandbox of its own.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The setting: "off" for a window each time; one window when it is not there.
pub const SETTING: &str = "one_window";
/// The command line option that starts a window of its own whatever the setting says: the
/// program starting itself again after an update, while the old window is still there.
pub const NEW_WINDOW: &str = "--new-window";
const FILE: &str = "instance";
const RECORDING_FILE: &str = "recording";
/// How long a program that was started waits for the window to answer. The window does not
/// take on what it is asked once that time is over: the program has opened its own by then.
const WAIT: Duration = Duration::from_secs(3);
const TOO_LATE: Duration = Duration::from_millis(2500);

/// What a program that was started asks of the open window.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Take a screenshot, starting the picker with this area if there is one.
    Capture(Option<[i32; 4]>),
    /// Open the picture or the recording in this file.
    Open(PathBuf),
    /// Only come to the front.
    Show,
    /// Take a screenshot after this many seconds.
    Delayed(u64),
    /// Record the screen.
    Record,
    /// Stop the recording of the screen that is going on, and come to the front with this
    /// activation token from the tray once the recording is saved.
    StopRecording(Option<String>),
}

/// The longest wait before a screenshot that may be asked for.
pub const LONGEST_DELAY: u64 = 600;

/// Seconds of a delay from the command line or from what was asked; None for nonsense.
pub fn parse_delay(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok().filter(|s| (1..=LONGEST_DELAY).contains(s))
}

impl Ask {
    fn line(&self) -> Option<String> {
        Some(match self {
            Ask::Capture(None) => "capture".into(),
            Ask::Capture(Some([x, y, w, h])) => format!("capture {x},{y},{w},{h}"),
            // a name with a line break in it would not fit on one line
            Ask::Open(path) => format!("open {}", path.to_str().filter(|p| !p.contains(['\n', '\r']))?),
            Ask::Show => "show".into(),
            Ask::Delayed(secs) => format!("capture-in {secs}"),
            Ask::Record => "record".into(),
            Ask::StopRecording(None) => "stop-recording".into(),
            Ask::StopRecording(Some(token)) => format!("stop-recording {token}"),
        })
    }

    fn parse(line: &str) -> Option<Ask> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match word {
            "capture" if rest.is_empty() => Some(Ask::Capture(None)),
            "capture" => crate::picker::parse_region(rest).map(|a| Ask::Capture(Some(a))),
            "open" if !rest.is_empty() => Some(Ask::Open(PathBuf::from(rest))),
            "show" if rest.is_empty() => Some(Ask::Show),
            "capture-in" => parse_delay(rest).map(Ask::Delayed),
            "record" if rest.is_empty() => Some(Ask::Record),
            "stop-recording" if rest.is_empty() => Some(Ask::StopRecording(None)),
            "stop-recording" => Some(Ask::StopRecording(Some(rest.to_string()))),
            _ => None,
        }
    }
}

/// Whether the user wants one window: the setting, on unless turned off.
pub fn wanted() -> bool {
    crate::models::read_setting(SETTING).is_none_or(|v| v != "off")
}

/// A relative path made whole: the open window was started in another folder.
pub fn whole(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

fn file() -> Option<PathBuf> {
    crate::models::data_dir().map(|d| d.join(FILE))
}

/// Hands `ask` to the open window. True if it took it on: the program has nothing more to do.
pub fn hand_over(ask: &Ask) -> bool {
    file().is_some_and(|f| hand_over_to(&f, ask))
}

fn hand_over_to(file: &Path, ask: &Ask) -> bool {
    let (Ok(text), Some(line)) = (std::fs::read_to_string(file), ask.line()) else { return false };
    // the file of a recording has the process number on a second line
    let Some((port, secret)) = text.lines().next().unwrap_or("").trim().split_once(' ').and_then(|(p, s)| Some((p.parse::<u16>().ok()?, s))) else { return false };
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&at, Duration::from_millis(500)) else { return false };
    let _ = stream.set_read_timeout(Some(WAIT));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    if stream.write_all(format!("{secret}\n{line}\n").as_bytes()).is_err() {
        return false;
    }
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).is_ok() && answer.trim() == "yes"
}

/// Something asked of the window, and where to say whether it was taken on.
pub struct Asked {
    pub ask: Ask,
    when: Instant,
    reply: mpsc::Sender<bool>,
}

impl Asked {
    /// Says whether the window took it on. Asked too long ago, it is not: the program that
    /// asked has opened its own window by now.
    pub fn answer(self, took: bool) {
        let _ = self.reply.send(took);
    }

    /// Whether the program that asked is still waiting for the answer.
    pub fn in_time(&self) -> bool {
        self.when.elapsed() < TOO_LATE
    }
}

/// The open window listening for programs that are started. Gone, it takes its file away.
pub struct Listener {
    asked: mpsc::Receiver<Asked>,
    file: PathBuf,
    mine: String,
    /// Whether this window has said in the file of a recording that it records.
    recording: bool,
    /// The lock on the file of a recording, held while this window records.
    #[cfg(unix)]
    recording_lock: Option<std::fs::File>,
}

impl Listener {
    /// What was asked since the last time.
    pub fn take(&self) -> Option<Asked> {
        self.asked.try_recv().ok()
    }

    fn recording_file(&self) -> PathBuf {
        self.file.with_file_name(RECORDING_FILE)
    }

    /// Says whether this window records the screen, writing or taking away the file of a
    /// recording when that changes.
    pub fn set_recording(&mut self, on: bool) {
        if on == self.recording {
            return;
        }
        self.recording = on;
        let file = self.recording_file();
        if on {
            let _ = write_private(&file, &format!("{}\n{}\n", self.mine, std::process::id()));
            #[cfg(unix)]
            {
                self.recording_lock = lock_shared(&file);
            }
        } else {
            self.drop_recording_file();
            #[cfg(unix)]
            {
                self.recording_lock = None;
            }
        }
    }

    fn drop_recording_file(&self) {
        let file = self.recording_file();
        // only if it is this window's
        if std::fs::read_to_string(&file).is_ok_and(|t| t.lines().next() == Some(self.mine.as_str())) {
            let _ = std::fs::remove_file(&file);
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.drop_recording_file();
        // only if no window started later has written its own there
        if std::fs::read_to_string(&self.file).is_ok_and(|t| t.trim() == self.mine) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// Whether a window records the screen now: the file of a recording is there, and the
/// process that wrote it is still running (a window that crashed leaves it behind).
pub fn recording() -> bool {
    file().is_some_and(|f| recording_in(&f.with_file_name(RECORDING_FILE)))
}

/// The process whose window records the screen now, for the tray of Windows to let that
/// window come to the front when the recording is stopped from the tray.
#[cfg(windows)]
pub fn recording_process() -> Option<u32> {
    file().and_then(|f| recorder_in(&f.with_file_name(RECORDING_FILE)))
}

fn recording_in(file: &Path) -> bool {
    recorder_in(file).is_some()
}

/// The number of the process that says in `file` that it records, if it still runs.
fn recorder_in(file: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(file).ok()?;
    let pid = text.lines().nth(1)?.trim().parse::<u32>().ok()?;
    #[cfg(target_os = "linux")]
    if ashpd::is_sandboxed() {
        return held(file).then_some(pid);
    }
    process_runs(pid).then_some(pid)
}

/// Opens `file` and takes a shared lock on it, which lasts as long as the file is open.
#[cfg(unix)]
fn lock_shared(file: &Path) -> Option<std::fs::File> {
    use std::os::fd::AsRawFd;
    let f = std::fs::File::open(file).ok()?;
    (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } == 0).then_some(f)
}

/// Whether a process holds a lock on `file`: one that ended, crashed included, holds none.
/// The lock taken to find out is let go at once.
#[cfg(unix)]
fn held(file: &Path) -> bool {
    use std::os::fd::AsRawFd;
    let Ok(f) = std::fs::File::open(file) else { return false };
    (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) }) != 0
}

fn process_runs(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        Path::new("/proc").join(pid.to_string()).exists()
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, STILL_ACTIVE};
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                // a number no process has is refused as such; a process that may not be
                // asked about is there all the same
                return GetLastError() != ERROR_INVALID_PARAMETER;
            }
            // a process that has ended is still found for as long as anything holds it
            let mut code = 0u32;
            let runs = GetExitCodeProcess(process, &mut code) == 0 || code == STILL_ACTIVE as u32;
            CloseHandle(process);
            runs
        }
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        // asks nothing of the process, only whether it may be sent a signal
        i32::try_from(pid).is_ok_and(|pid| unsafe { libc::kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        true
    }
}

/// Asks the window that records the screen to stop, and to come to the front with the
/// activation token of the click in the tray, if there is one. True if it did.
pub fn stop_recording(token: Option<String>) -> bool {
    // a token is one word; anything else is left out rather than sent broken
    let token = token.filter(|t| !t.is_empty() && !t.contains(char::is_whitespace));
    file().is_some_and(|f| hand_over_to(&f.with_file_name(RECORDING_FILE), &Ask::StopRecording(token)))
}

/// A secret no other program can guess: 128 bits the system made up for this process.
fn secret() -> String {
    use std::hash::{BuildHasher, Hasher};
    let part = || {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        h.write_u32(std::process::id());
        h.finish()
    };
    format!("{:016x}{:016x}", part(), part())
}

/// Starts listening for programs that are started, `wake` being called when one asks.
pub fn listen(wake: impl Fn() + Send + 'static) -> Option<Listener> {
    listen_at(&file()?, wake)
}

fn listen_at(file: &Path, wake: impl Fn() + Send + 'static) -> Option<Listener> {
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let port = server.local_addr().ok()?.port();
    let secret = secret();
    let mine = format!("{port} {secret}");
    std::fs::create_dir_all(file.parent()?).ok()?;
    write_private(file, &format!("{mine}\n")).ok()?;
    let (tx, asked) = mpsc::channel();
    std::thread::Builder::new()
        .name("instance".into())
        .spawn(move || {
            for stream in server.incoming().flatten() {
                if serve(stream, &secret, &tx, &wake).is_err() {
                    // the window is gone
                    break;
                }
            }
        })
        .ok()?;
    Some(Listener {
        asked,
        file: file.to_path_buf(),
        mine,
        recording: false,
        #[cfg(unix)]
        recording_lock: None,
    })
}

/// One program that connected. An error only when the window is gone.
fn serve(stream: TcpStream, secret: &str, tx: &mpsc::Sender<Asked>, wake: &dyn Fn()) -> Result<(), ()> {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let Ok(mut writer) = stream.try_clone() else { return Ok(()) };
    let mut reader = BufReader::new(stream);
    let (mut theirs, mut line) = (String::new(), String::new());
    if reader.read_line(&mut theirs).is_err() || reader.read_line(&mut line).is_err() || theirs.trim_end() != secret {
        return Ok(());
    }
    let Some(ask) = Ask::parse(line.trim_end()) else {
        let _ = writer.write_all(b"no\n");
        return Ok(());
    };
    let (reply, answer) = mpsc::channel();
    tx.send(Asked { ask, when: Instant::now(), reply }).map_err(|_| ())?;
    // woken again and again until it answers: a window out of sight may let a single
    // wake pass without drawing itself
    let start = Instant::now();
    let took = loop {
        wake();
        match answer.recv_timeout(Duration::from_millis(100)) {
            Ok(took) => break took,
            Err(mpsc::RecvTimeoutError::Timeout) if start.elapsed() < WAIT => continue,
            Err(_) => break false,
        }
    };
    let _ = writer.write_all(if took { b"yes\n" } else { b"no\n" });
    Ok(())
}

/// Writes a file only the user can read.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skrinchik-instance-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(FILE)
    }

    #[test]
    fn what_is_asked_goes_on_one_line_and_comes_back_the_same() {
        for ask in [Ask::Capture(None), Ask::Capture(Some([-10, 20, 300, 400])), Ask::Open(PathBuf::from("/tmp/Снимок экрана 1.png")), Ask::Show, Ask::Delayed(3), Ask::Delayed(10), Ask::Record, Ask::StopRecording(None), Ask::StopRecording(Some("gnome-shell/Skrinchik/42-1-host_TIME123".into()))] {
            assert_eq!(Ask::parse(&ask.line().unwrap()), Some(ask));
        }
        assert_eq!(Ask::Open(PathBuf::from("a\nb")).line(), None);
        for wrong in ["", "capture x", "open", "show me", "delete /", "capture-in", "capture-in 0", "capture-in 601", "capture-in -3", "record now"] {
            assert_eq!(Ask::parse(wrong), None, "{wrong}");
        }
    }

    /// Hands `ask` over on another thread while this one plays the window's part.
    fn ask_window(file: &Path, listener: &Listener, ask: Ask, took: impl Fn(&Asked) -> bool) -> (bool, Option<Ask>) {
        let sender = {
            let (file, ask) = (file.to_path_buf(), ask);
            std::thread::spawn(move || hand_over_to(&file, &ask))
        };
        let end = Instant::now() + Duration::from_secs(4);
        let mut seen = None;
        while Instant::now() < end && !sender.is_finished() {
            if let Some(asked) = listener.take() {
                seen = Some(asked.ask.clone());
                let t = took(&asked);
                asked.answer(t);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (sender.join().unwrap(), seen)
    }

    #[test]
    fn a_program_that_is_started_hands_over_to_the_open_window() {
        let file = temp("over");
        let listener = listen_at(&file, || {}).unwrap();
        let (took, seen) = ask_window(&file, &listener, Ask::Open(PathBuf::from("/tmp/a.png")), |_| true);
        assert!(took);
        assert_eq!(seen, Some(Ask::Open(PathBuf::from("/tmp/a.png"))));
        // a busy window says no, and the program opens its own
        let (took, seen) = ask_window(&file, &listener, Ask::Capture(None), |_| false);
        assert!(!took && seen == Some(Ask::Capture(None)));
        // gone, the window takes its file with it, and nothing answers
        drop(listener);
        assert!(!file.exists());
        assert!(!hand_over_to(&file, &Ask::Show));
    }

    #[test]
    fn a_program_that_does_not_know_the_secret_is_not_listened_to() {
        let file = temp("secret");
        let listener = listen_at(&file, || {}).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let port = text.split(' ').next().unwrap().to_string();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::write(&file, format!("{port} 0123456789abcdef0123456789abcdef\n")).unwrap();
        let (took, seen) = ask_window(&file, &listener, Ask::Show, |_| true);
        assert!(!took && seen.is_none());
        // and the file that is not its own any more is left where it is
        drop(listener);
        assert!(file.exists());
    }

    #[test]
    fn a_file_left_by_a_window_that_is_gone_is_no_window() {
        let file = temp("stale");
        // a port nobody listens on any more
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        std::fs::write(&file, format!("{port} 00\n")).unwrap();
        assert!(!hand_over_to(&file, &Ask::Show));
        std::fs::write(&file, "nonsense").unwrap();
        assert!(!hand_over_to(&file, &Ask::Show));
        // and a window started now writes its own over it
        let listener = listen_at(&file, || {}).unwrap();
        let (took, _) = ask_window(&file, &listener, Ask::Show, |_| true);
        assert!(took);
    }

    #[test]
    fn the_window_that_records_is_found_and_asked_to_stop_even_when_another_window_opened_later() {
        let file = temp("rec");
        let mut recorder = listen_at(&file, || {}).unwrap();
        let rec_file = file.with_file_name(RECORDING_FILE);
        assert!(!recording_in(&rec_file));
        recorder.set_recording(true);
        assert!(recording_in(&rec_file));
        // a window opened later takes the file of the open window, not that of the recording
        let later = listen_at(&file, || {}).unwrap();
        let (took, seen) = ask_window(&rec_file, &recorder, Ask::StopRecording(None), |_| true);
        assert!(took && seen == Some(Ask::StopRecording(None)));
        assert!(later.take().is_none());
        recorder.set_recording(false);
        assert!(!rec_file.exists() && !recording_in(&rec_file));
        // gone while recording, the window takes the file with it
        recorder.set_recording(true);
        drop(recorder);
        assert!(!rec_file.exists());
    }

    #[test]
    fn a_recording_file_left_by_a_process_that_is_gone_is_no_recording() {
        let file = temp("rec-stale").with_file_name(RECORDING_FILE);
        std::fs::write(&file, "1 00\n").unwrap();
        assert!(!recording_in(&file), "no process number");
        // process numbers stop well below this, and on Windows none is odd
        std::fs::write(&file, "1 00\n999999999\n").unwrap();
        assert!(!recording_in(&file));
        std::fs::write(&file, format!("1 00\n{}\n", std::process::id())).unwrap();
        assert!(recording_in(&file));
    }

    #[cfg(unix)]
    #[test]
    fn the_file_of_a_recording_is_held_for_as_long_as_the_window_records() {
        let file = temp("rec-lock");
        let mut recorder = listen_at(&file, || {}).unwrap();
        let rec_file = file.with_file_name(RECORDING_FILE);
        recorder.set_recording(true);
        assert!(held(&rec_file));
        recorder.set_recording(false);
        assert!(!held(&rec_file));
        // a file left by a window that crashed is held by nobody
        std::fs::write(&rec_file, format!("1 00\n{}\n", std::process::id())).unwrap();
        assert!(!held(&rec_file));
        recorder.set_recording(true);
        drop(recorder);
        assert!(!held(&rec_file));
    }

    #[test]
    fn what_was_asked_too_long_ago_is_not_taken_on() {
        let file = temp("late");
        let listener = listen_at(&file, || {}).unwrap();
        let (took, seen) = ask_window(&file, &listener, Ask::Show, |asked| {
            std::thread::sleep(TOO_LATE + Duration::from_millis(100));
            asked.in_time()
        });
        assert!(!took && seen == Some(Ask::Show));
    }
}
