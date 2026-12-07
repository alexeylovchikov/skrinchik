//! Reading the pictures of a screen that is being shared, from PipeWire (Linux).
//!
//! The PipeWire library is loaded when a recording starts and is not linked into the program:
//! Skrinchik has to start on a system without it, and to be built where its headers are not
//! installed. What is declared here is the small part of its interface that a reader of one
//! video stream needs, as the library has kept it since version 0.3.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

/// One picture of the stream, as it lies in the memory the system shares: valid only while
/// the function it was given to runs.
pub struct Raw<'a> {
    pub data: &'a [u8],
    pub width: usize,
    pub height: usize,
    /// Bytes from the start of one row to the start of the next.
    pub stride: usize,
    /// Four bytes a pixel: blue, green, red and one more when set, red, green, blue and one
    /// more otherwise.
    pub bgr: bool,
}

/// Called with every picture, on the thread of the stream: it must not take long.
pub type OnFrame = Box<dyn FnMut(&Raw) + Send>;
/// Called once when the stream is over: the screen is no longer shared (`None`) or something
/// went wrong (what the system said).
pub type OnEnd = Box<dyn FnMut(Option<String>) + Send>;

type Ptr = *mut c_void;

struct Api {
    _lib: libloading::Library,
    thread_loop_new: unsafe extern "C" fn(*const c_char, *const c_void) -> Ptr,
    thread_loop_destroy: unsafe extern "C" fn(Ptr),
    thread_loop_start: unsafe extern "C" fn(Ptr) -> c_int,
    thread_loop_stop: unsafe extern "C" fn(Ptr),
    thread_loop_lock: unsafe extern "C" fn(Ptr),
    thread_loop_unlock: unsafe extern "C" fn(Ptr),
    thread_loop_get_loop: unsafe extern "C" fn(Ptr) -> Ptr,
    context_new: unsafe extern "C" fn(Ptr, Ptr, usize) -> Ptr,
    context_destroy: unsafe extern "C" fn(Ptr),
    context_connect: unsafe extern "C" fn(Ptr, Ptr, usize) -> Ptr,
    context_connect_fd: unsafe extern "C" fn(Ptr, c_int, Ptr, usize) -> Ptr,
    properties_new: unsafe extern "C" fn(*const c_char, ...) -> Ptr,
    stream_new: unsafe extern "C" fn(Ptr, *const c_char, Ptr) -> Ptr,
    stream_destroy: unsafe extern "C" fn(Ptr),
    stream_add_listener: unsafe extern "C" fn(Ptr, *mut Hook, *const Events, *mut c_void),
    stream_connect: unsafe extern "C" fn(Ptr, c_int, u32, c_int, *mut *const u64, u32) -> c_int,
    stream_disconnect: unsafe extern "C" fn(Ptr) -> c_int,
    stream_update_params: unsafe extern "C" fn(Ptr, *mut *const u64, u32) -> c_int,
    stream_dequeue_buffer: unsafe extern "C" fn(Ptr) -> *mut Buffer,
    stream_queue_buffer: unsafe extern "C" fn(Ptr, *mut Buffer) -> c_int,
}

// Only addresses of functions of a library that stays loaded.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

/// The library, loaded and started once and kept for as long as the program runs.
fn api() -> Result<&'static Api, String> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let lib = libloading::Library::new("libpipewire-0.3.so.0").map_err(|e| e.to_string())?;
        macro_rules! sym {
            ($name:literal) => {
                *lib.get(concat!($name, "\0").as_bytes()).map_err(|e| e.to_string())?
            };
        }
        let init: unsafe extern "C" fn(*mut c_int, *mut c_void) = sym!("pw_init");
        let api = Api {
            thread_loop_new: sym!("pw_thread_loop_new"),
            thread_loop_destroy: sym!("pw_thread_loop_destroy"),
            thread_loop_start: sym!("pw_thread_loop_start"),
            thread_loop_stop: sym!("pw_thread_loop_stop"),
            thread_loop_lock: sym!("pw_thread_loop_lock"),
            thread_loop_unlock: sym!("pw_thread_loop_unlock"),
            thread_loop_get_loop: sym!("pw_thread_loop_get_loop"),
            context_new: sym!("pw_context_new"),
            context_destroy: sym!("pw_context_destroy"),
            context_connect: sym!("pw_context_connect"),
            context_connect_fd: sym!("pw_context_connect_fd"),
            properties_new: sym!("pw_properties_new"),
            stream_new: sym!("pw_stream_new"),
            stream_destroy: sym!("pw_stream_destroy"),
            stream_add_listener: sym!("pw_stream_add_listener"),
            stream_connect: sym!("pw_stream_connect"),
            stream_disconnect: sym!("pw_stream_disconnect"),
            stream_update_params: sym!("pw_stream_update_params"),
            stream_dequeue_buffer: sym!("pw_stream_dequeue_buffer"),
            stream_queue_buffer: sym!("pw_stream_queue_buffer"),
            _lib: lib,
        };
        init(std::ptr::null_mut(), std::ptr::null_mut());
        Ok(api)
    })
    .as_ref()
    .map_err(|e| e.clone())
}

// ------------------------------------------------------------ the library's structures

#[repr(C)]
struct Hook {
    link: [*mut c_void; 2],
    funcs: *const c_void,
    data: *mut c_void,
    removed: *const c_void,
    private: *mut c_void,
}

/// `pw_stream_events`, version 2. A library that knows an older version reads fewer fields.
#[repr(C)]
struct Events {
    version: u32,
    destroy: *const c_void,
    state_changed: unsafe extern "C" fn(*mut c_void, c_int, c_int, *const c_char),
    control_info: *const c_void,
    io_changed: *const c_void,
    param_changed: unsafe extern "C" fn(*mut c_void, u32, *const u32),
    add_buffer: *const c_void,
    remove_buffer: *const c_void,
    process: unsafe extern "C" fn(*mut c_void),
    drained: *const c_void,
    command: *const c_void,
    trigger_done: *const c_void,
}

/// The start of `pw_buffer`: the rest is not read here.
#[repr(C)]
struct Buffer {
    buffer: *mut SpaBuffer,
}

#[repr(C)]
struct SpaBuffer {
    n_metas: u32,
    n_datas: u32,
    metas: *mut c_void,
    datas: *mut SpaData,
}

#[repr(C)]
struct SpaData {
    kind: u32,
    flags: u32,
    fd: i64,
    mapoffset: u32,
    maxsize: u32,
    data: *mut c_void,
    chunk: *mut SpaChunk,
}

#[repr(C)]
struct SpaChunk {
    offset: u32,
    size: u32,
    stride: i32,
    flags: i32,
}

// ------------------------------------------------------------ the numbers of its protocol

const TYPE_ID: u32 = 3;
const TYPE_INT: u32 = 4;
const TYPE_RECTANGLE: u32 = 10;
const TYPE_FRACTION: u32 = 11;
const TYPE_OBJECT: u32 = 15;
const TYPE_CHOICE: u32 = 19;
const CHOICE_RANGE: u32 = 1;
const CHOICE_ENUM: u32 = 3;
const OBJECT_FORMAT: u32 = 0x40003;
const OBJECT_PARAM_BUFFERS: u32 = 0x40004;
const PARAM_ENUM_FORMAT: u32 = 3;
const PARAM_FORMAT: u32 = 4;
const PARAM_BUFFERS: u32 = 5;
const FORMAT_MEDIA_TYPE: u32 = 1;
const FORMAT_MEDIA_SUBTYPE: u32 = 2;
const FORMAT_VIDEO_FORMAT: u32 = 0x20001;
const FORMAT_VIDEO_SIZE: u32 = 0x20003;
const FORMAT_VIDEO_FRAMERATE: u32 = 0x20004;
const MEDIA_TYPE_VIDEO: u32 = 2;
const MEDIA_SUBTYPE_RAW: u32 = 1;
const VIDEO_RGBX: u32 = 7;
const VIDEO_BGRX: u32 = 8;
const VIDEO_RGBA: u32 = 11;
const VIDEO_BGRA: u32 = 12;
const BUFFERS_DATA_TYPE: u32 = 6;
/// Memory given as a pointer or as a file to map: the kinds a program can read without a
/// graphics card.
const DATA_MEM_PTR_OR_FD: u32 = (1 << 1) | (1 << 2);
const CHUNK_CORRUPTED: i32 = 1;
const STATE_ERROR: c_int = -1;
const STATE_UNCONNECTED: c_int = 0;
const STATE_STREAMING: c_int = 3;
const DIRECTION_INPUT: c_int = 0;
const FLAG_AUTOCONNECT: c_int = 1;
const FLAG_MAP_BUFFERS: c_int = 1 << 2;

/// A value as PipeWire passes it ("pod"): an object with properties, built from 32-bit words.
struct Pod(Vec<u32>);

impl Pod {
    fn object(kind: u32, id: u32) -> Self {
        Pod(vec![0, TYPE_OBJECT, kind, id])
    }

    /// `value` is a whole value with its header, an even number of words long.
    fn prop(&mut self, key: u32, value: &[u32]) {
        debug_assert!(value.len() % 2 == 0);
        self.0.extend_from_slice(&[key, 0]);
        self.0.extend_from_slice(value);
    }

    /// The finished value, in memory aligned as the library expects.
    fn finish(mut self) -> Vec<u64> {
        self.0[0] = (self.0.len() as u32 - 2) * 4;
        self.0.chunks(2).map(|w| if cfg!(target_endian = "little") { w[0] as u64 | (w[1] as u64) << 32 } else { (w[0] as u64) << 32 | w[1] as u64 }).collect()
    }
}

fn id(v: u32) -> [u32; 4] {
    [4, TYPE_ID, v, 0]
}

fn int(v: u32) -> [u32; 4] {
    [4, TYPE_INT, v, 0]
}

/// A choice among `values`, the first of them the preferred one; each takes `size` bytes.
fn choice(kind: u32, child: u32, size: u32, values: &[u32]) -> Vec<u32> {
    let mut p = vec![16 + values.len() as u32 * 4, TYPE_CHOICE, kind, 0, size, child];
    p.extend_from_slice(values);
    if p.len() % 2 == 1 {
        p.push(0);
    }
    p
}

/// What the program can take: plain pixels of four bytes, of any size, as often as they come.
fn wanted_format() -> Vec<u64> {
    let mut p = Pod::object(OBJECT_FORMAT, PARAM_ENUM_FORMAT);
    p.prop(FORMAT_MEDIA_TYPE, &id(MEDIA_TYPE_VIDEO));
    p.prop(FORMAT_MEDIA_SUBTYPE, &id(MEDIA_SUBTYPE_RAW));
    p.prop(FORMAT_VIDEO_FORMAT, &choice(CHOICE_ENUM, TYPE_ID, 4, &[VIDEO_BGRX, VIDEO_BGRX, VIDEO_RGBX, VIDEO_BGRA, VIDEO_RGBA]));
    p.prop(FORMAT_VIDEO_SIZE, &choice(CHOICE_RANGE, TYPE_RECTANGLE, 8, &[1920, 1080, 1, 1, 16384, 16384]));
    p.prop(FORMAT_VIDEO_FRAMERATE, &choice(CHOICE_RANGE, TYPE_FRACTION, 8, &[30, 1, 0, 1, 360, 1]));
    p.finish()
}

fn wanted_buffers() -> Vec<u64> {
    let mut p = Pod::object(OBJECT_PARAM_BUFFERS, PARAM_BUFFERS);
    p.prop(BUFFERS_DATA_TYPE, &int(DATA_MEM_PTR_OR_FD));
    p.finish()
}

/// The size and the order of colours in a format the two sides agreed on; `None` if it is
/// not one of those asked for.
fn read_format(words: &[u32]) -> Option<(usize, usize, bool)> {
    if words.len() < 4 || words[1] != TYPE_OBJECT || words[2] != OBJECT_FORMAT {
        return None;
    }
    let end = (2 + words[0] as usize / 4).min(words.len());
    let (mut at, mut format, mut size) = (4, None, None);
    while at + 4 <= end {
        let (key, len, kind) = (words[at], words[at + 2] as usize, words[at + 3]);
        // a value may come wrapped as a choice with nothing left to choose: its first value
        let (kind, body) = if kind == TYPE_CHOICE && at + 8 <= end { (words[at + 7], at + 8) } else { (kind, at + 4) };
        match (key, kind) {
            (FORMAT_VIDEO_FORMAT, TYPE_ID) if body < end => format = Some(words[body]),
            (FORMAT_VIDEO_SIZE, TYPE_RECTANGLE) if body + 1 < end => size = Some((words[body] as usize, words[body + 1] as usize)),
            _ => {}
        }
        at += 4 + len.div_ceil(8) * 2;
    }
    let (w, h) = size?;
    let bgr = match format? {
        VIDEO_BGRX | VIDEO_BGRA => true,
        VIDEO_RGBX | VIDEO_RGBA => false,
        _ => return None,
    };
    (w > 0 && h > 0).then_some((w, h, bgr))
}

// ------------------------------------------------------------ the stream

/// What the functions the library calls work with. It stays where it is for as long as the
/// stream lives.
struct State {
    api: &'static Api,
    stream: Ptr,
    format: Option<(usize, usize, bool)>,
    streaming: bool,
    ended: bool,
    on_frame: OnFrame,
    on_end: OnEnd,
}

impl State {
    fn end(&mut self, why: Option<String>) {
        if !self.ended {
            self.ended = true;
            (self.on_end)(why);
        }
    }
}

unsafe extern "C" fn state_changed(data: *mut c_void, _old: c_int, state: c_int, error: *const c_char) {
    let s = unsafe { &mut *(data as *mut State) };
    match state {
        STATE_STREAMING => s.streaming = true,
        // What was shared is gone: the user stopped sharing, or closed the window. PipeWire
        // calls that an error too ("no more input formats"), once the pictures have been coming.
        STATE_ERROR | STATE_UNCONNECTED if s.streaming => s.end(None),
        STATE_ERROR => {
            let why = if error.is_null() { String::new() } else { unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned() };
            s.end(Some(why));
        }
        _ => {}
    }
}

unsafe extern "C" fn param_changed(data: *mut c_void, id: u32, param: *const u32) {
    let s = unsafe { &mut *(data as *mut State) };
    if id != PARAM_FORMAT || param.is_null() {
        return;
    }
    // the first word of a value is the length of what follows its two-word header
    let len = 2 + unsafe { *param } as usize / 4;
    let words = unsafe { std::slice::from_raw_parts(param, len) };
    s.format = read_format(words);
    if s.format.is_none() {
        s.end(Some("unknown video format".into()));
        return;
    }
    let buffers = wanted_buffers();
    let mut params = [buffers.as_ptr()];
    unsafe { (s.api.stream_update_params)(s.stream, params.as_mut_ptr(), 1) };
}

unsafe extern "C" fn process(data: *mut c_void) {
    let s = unsafe { &mut *(data as *mut State) };
    // only the newest picture is of use: older ones that waited go straight back
    let mut newest: *mut Buffer = std::ptr::null_mut();
    loop {
        let b = unsafe { (s.api.stream_dequeue_buffer)(s.stream) };
        if b.is_null() {
            break;
        }
        if !newest.is_null() {
            unsafe { (s.api.stream_queue_buffer)(s.stream, newest) };
        }
        newest = b;
    }
    if newest.is_null() {
        return;
    }
    if let (Some(raw), false) = (unsafe { picture(newest, s.format) }, s.ended) {
        (s.on_frame)(&raw);
    }
    unsafe { (s.api.stream_queue_buffer)(s.stream, newest) };
}

/// The picture in a buffer, if it holds a whole one in memory that can be read.
unsafe fn picture<'a>(buffer: *mut Buffer, format: Option<(usize, usize, bool)>) -> Option<Raw<'a>> {
    unsafe {
        let (width, height, bgr) = format?;
        let buf = (*buffer).buffer;
        if buf.is_null() || (*buf).n_datas == 0 || (*buf).datas.is_null() {
            return None;
        }
        let d = &*(*buf).datas;
        if d.data.is_null() || d.chunk.is_null() {
            return None;
        }
        let c = &*d.chunk;
        let stride = if c.stride > 0 { c.stride as usize } else { width * 4 };
        let (offset, size) = (c.offset as usize, c.size as usize);
        let needed = stride * (height - 1) + width * 4;
        if c.flags & CHUNK_CORRUPTED != 0 || stride < width * 4 || size < needed || offset + size > d.maxsize as usize {
            return None;
        }
        let data = std::slice::from_raw_parts((d.data as *const u8).add(offset), needed);
        Some(Raw { data, width, height, stride, bgr })
    }
}

/// A video stream being read. Dropping it stops the reading.
pub struct Stream {
    api: &'static Api,
    thread_loop: Ptr,
    context: Ptr,
    stream: Ptr,
    // what the library holds pointers to
    _hook: Box<Hook>,
    _events: Box<Events>,
    _state: Box<State>,
}

// The library's objects are only touched under the lock of its own thread.
unsafe impl Send for Stream {}

impl Stream {
    /// Starts reading the stream `node`. `remote` is the connection the system handed over
    /// for this (it is closed with the stream); without one, the user's own PipeWire is asked.
    pub fn open(remote: Option<std::os::fd::OwnedFd>, node: u32, on_frame: OnFrame, on_end: OnEnd) -> Result<Stream, String> {
        use std::os::fd::IntoRawFd;
        let api = api()?;
        unsafe {
            let thread_loop = (api.thread_loop_new)(c"skrinchik-record".as_ptr(), std::ptr::null());
            if thread_loop.is_null() {
                return Err("pw_thread_loop_new".into());
            }
            let context = (api.context_new)((api.thread_loop_get_loop)(thread_loop), std::ptr::null_mut(), 0);
            if context.is_null() {
                (api.thread_loop_destroy)(thread_loop);
                return Err("pw_context_new".into());
            }
            if (api.thread_loop_start)(thread_loop) < 0 {
                (api.context_destroy)(context);
                (api.thread_loop_destroy)(thread_loop);
                return Err("pw_thread_loop_start".into());
            }
            (api.thread_loop_lock)(thread_loop);
            let core = match remote {
                Some(fd) => (api.context_connect_fd)(context, fd.into_raw_fd(), std::ptr::null_mut(), 0),
                None => (api.context_connect)(context, std::ptr::null_mut(), 0),
            };
            let end = std::ptr::null::<c_char>();
            let props = (api.properties_new)(c"media.type".as_ptr(), c"Video".as_ptr(), c"media.category".as_ptr(), c"Capture".as_ptr(), c"media.role".as_ptr(), c"Screen".as_ptr(), end);
            let stream = if core.is_null() { std::ptr::null_mut() } else { (api.stream_new)(core, c"skrinchik".as_ptr(), props) };
            if stream.is_null() {
                (api.thread_loop_unlock)(thread_loop);
                (api.thread_loop_stop)(thread_loop);
                (api.context_destroy)(context);
                (api.thread_loop_destroy)(thread_loop);
                return Err(if core.is_null() { "pw_context_connect" } else { "pw_stream_new" }.into());
            }
            let mut state = Box::new(State { api, stream, format: None, streaming: false, ended: false, on_frame, on_end });
            let events = Box::new(Events {
                version: 2,
                destroy: std::ptr::null(),
                state_changed,
                control_info: std::ptr::null(),
                io_changed: std::ptr::null(),
                param_changed,
                add_buffer: std::ptr::null(),
                remove_buffer: std::ptr::null(),
                process,
                drained: std::ptr::null(),
                command: std::ptr::null(),
                trigger_done: std::ptr::null(),
            });
            let mut hook: Box<Hook> = Box::new(std::mem::zeroed());
            (api.stream_add_listener)(stream, &mut *hook, &*events, &mut *state as *mut State as *mut c_void);
            let format = wanted_format();
            let mut params = [format.as_ptr()];
            let res = (api.stream_connect)(stream, DIRECTION_INPUT, node, FLAG_AUTOCONNECT | FLAG_MAP_BUFFERS, params.as_mut_ptr(), 1);
            (api.thread_loop_unlock)(thread_loop);
            let me = Stream { api, thread_loop, context, stream, _hook: hook, _events: events, _state: state };
            if res < 0 {
                return Err("pw_stream_connect".into());
            }
            Ok(me)
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            (self.api.thread_loop_lock)(self.thread_loop);
            (self.api.stream_disconnect)(self.stream);
            (self.api.stream_destroy)(self.stream);
            (self.api.thread_loop_unlock)(self.thread_loop);
            (self.api.thread_loop_stop)(self.thread_loop);
            // the connection goes with the context
            (self.api.context_destroy)(self.context);
            (self.api.thread_loop_destroy)(self.thread_loop);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(pod: &[u64]) -> Vec<u32> {
        pod.iter().flat_map(|w| [*w as u32, (*w >> 32) as u32]).collect()
    }

    #[test]
    fn the_wanted_format_is_laid_out_as_the_protocol_says() {
        let w = words(&wanted_format());
        // the length of what follows the header, and that header
        assert_eq!(w[0] as usize, (w.len() - 2) * 4);
        assert_eq!(&w[1..4], &[TYPE_OBJECT, OBJECT_FORMAT, PARAM_ENUM_FORMAT]);
        // first property: the media type, a plain id padded to eight bytes
        assert_eq!(&w[4..10], &[FORMAT_MEDIA_TYPE, 0, 4, TYPE_ID, MEDIA_TYPE_VIDEO, 0]);
        // third: the pixel formats, a choice of five ids of four bytes
        assert_eq!(&w[16..24], &[FORMAT_VIDEO_FORMAT, 0, 16 + 5 * 4, TYPE_CHOICE, CHOICE_ENUM, 0, 4, TYPE_ID]);
        assert_eq!(w.len() % 2, 0);
    }

    #[test]
    fn a_fixed_format_is_read_back() {
        let mut p = Pod::object(OBJECT_FORMAT, PARAM_FORMAT);
        p.prop(FORMAT_MEDIA_TYPE, &id(MEDIA_TYPE_VIDEO));
        p.prop(FORMAT_MEDIA_SUBTYPE, &id(MEDIA_SUBTYPE_RAW));
        p.prop(FORMAT_VIDEO_FORMAT, &id(VIDEO_RGBA));
        p.prop(FORMAT_VIDEO_SIZE, &[8, TYPE_RECTANGLE, 2560, 1440]);
        p.prop(FORMAT_VIDEO_FRAMERATE, &[8, TYPE_FRACTION, 0, 1]);
        assert_eq!(read_format(&words(&p.finish())), Some((2560, 1440, false)));
    }

    #[test]
    fn a_format_still_wrapped_as_a_choice_is_read_by_its_first_value() {
        assert_eq!(read_format(&words(&wanted_format())), Some((1920, 1080, true)));
    }

    #[test]
    fn a_format_the_program_cannot_read_is_refused() {
        let mut p = Pod::object(OBJECT_FORMAT, PARAM_FORMAT);
        p.prop(FORMAT_VIDEO_FORMAT, &id(2));
        p.prop(FORMAT_VIDEO_SIZE, &[8, TYPE_RECTANGLE, 640, 480]);
        assert_eq!(read_format(&words(&p.finish())), None);
        assert_eq!(read_format(&[]), None);
    }

    /// Reads a real stream for two seconds: `SKRINCHIK_TEST_PIPEWIRE_NODE=<node> cargo test
    /// pipewire -- --ignored --nocapture`, with a screen being shared as that node.
    #[test]
    #[ignore]
    fn reads_pictures_of_a_shared_screen() {
        let node: u32 = std::env::var("SKRINCHIK_TEST_PIPEWIRE_NODE").expect("the node to read").parse().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let tx2 = tx.clone();
        let stream = Stream::open(
            None,
            node,
            Box::new(move |raw| {
                let _ = tx.send(Ok((raw.width, raw.height, raw.stride, raw.bgr, raw.data[..4].to_vec())));
            }),
            Box::new(move |why| {
                let _ = tx2.send(Err(why));
            }),
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        drop(stream);
        let got: Vec<_> = rx.try_iter().collect();
        println!("{} pictures; first: {:?}", got.len(), got.first());
        assert!(got.iter().any(|g| g.is_ok()), "no picture came");
    }
}
