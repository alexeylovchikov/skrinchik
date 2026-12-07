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

/// The mouse pointer, where the stream tells of it apart from the pictures.
#[derive(Clone, Default)]
pub struct Pointer {
    /// Whether it is on the picture now.
    pub shown: bool,
    /// Where its point is (the tip of an arrow), in pixels of the picture.
    pub x: i32,
    pub y: i32,
    /// What it looks like. Another one is given when the look changes.
    pub look: std::sync::Arc<Look>,
}

/// What a pointer looks like: rows of pixels of four bytes, red, green, blue each already
/// multiplied by the fourth, how much of the pixel it covers.
#[derive(Default, PartialEq, Debug)]
pub struct Look {
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
    /// Where the point of the pointer lies in it.
    pub hot: (i32, i32),
}

/// Called with every picture, and with every move of a pointer that is told of apart from
/// them (then there may be no picture), on the thread of the stream: it must not take long.
/// The pointer is given from the moment the stream first tells of one.
pub type OnFrame = Box<dyn FnMut(Option<&Raw>, Option<&Pointer>) + Send>;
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
    metas: *mut SpaMeta,
    datas: *mut SpaData,
}

#[repr(C)]
struct SpaMeta {
    kind: u32,
    size: u32,
    data: *mut c_void,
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
const OBJECT_PARAM_META: u32 = 0x40005;
const PARAM_META: u32 = 6;
const META_TYPE: u32 = 1;
const META_SIZE: u32 = 2;
const META_CURSOR: u32 = 5;
/// The pointer's place and look as they lie in a buffer: `spa_meta_cursor` and, where it
/// says, `spa_meta_bitmap` followed by the pixels.
const CURSOR_HEAD: usize = 28;
const BITMAP_HEAD: usize = 20;
/// A look of the pointer larger than this (a side, in pixels) is not asked room for.
const LOOK_MOST: usize = 1024;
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

/// Room for the pointer in every buffer: enough for a look of 256 pixels a side by choice,
/// and whatever the other side has between the least and the most.
fn wanted_pointer() -> Vec<u64> {
    let room = |side: usize| (CURSOR_HEAD + BITMAP_HEAD + side * side * 4) as u32;
    let mut p = Pod::object(OBJECT_PARAM_META, PARAM_META);
    p.prop(META_TYPE, &id(META_CURSOR));
    p.prop(META_SIZE, &choice(CHOICE_RANGE, TYPE_INT, 4, &[room(256), room(1), room(LOOK_MOST)]));
    p.finish()
}

/// What a buffer says of the pointer.
#[derive(PartialEq, Debug)]
enum Told {
    /// It is not on the picture.
    Away,
    /// Where its point is, and its look when that is new.
    At(i32, i32, Option<Look>),
}

/// Reads what a buffer says of the pointer from the memory set aside for that. Nothing in
/// it is taken on trust: a look that does not lie whole inside `bytes` is not read.
fn read_pointer(bytes: &[u8]) -> Option<Told> {
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
    if bytes.len() < CURSOR_HEAD {
        return None;
    }
    if word(0)? == 0 {
        return Some(Told::Away);
    }
    let (x, y) = (word(8)? as i32, word(12)? as i32);
    let hot = (word(16)? as i32, word(20)? as i32);
    let bitmap = word(24)? as usize;
    if bitmap < CURSOR_HEAD || bitmap.checked_add(BITMAP_HEAD).is_none_or(|end| end > bytes.len()) {
        return Some(Told::At(x, y, None));
    }
    let (format, width, height) = (word(bitmap)?, word(bitmap + 4)? as usize, word(bitmap + 8)? as usize);
    let (stride, offset) = (word(bitmap + 12)? as i32, word(bitmap + 16)? as usize);
    // a look with nothing in it: the pointer is there, and not to be seen
    let nothing = || Some(Told::At(x, y, Some(Look::default())));
    if width == 0 || height == 0 || offset < BITMAP_HEAD {
        return nothing();
    }
    let bgr = match format {
        VIDEO_BGRX | VIDEO_BGRA => true,
        VIDEO_RGBX | VIDEO_RGBA => false,
        _ => return nothing(),
    };
    let solid = matches!(format, VIDEO_BGRX | VIDEO_RGBX);
    let stride = if stride > 0 { stride as usize } else { width * 4 };
    if width > LOOK_MOST || height > LOOK_MOST || stride < width * 4 {
        return nothing();
    }
    let Some(pixels) = bytes.get(bitmap + offset..).filter(|p| p.len() >= stride * (height - 1) + width * 4) else {
        return nothing();
    };
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        for p in pixels[row * stride..][..width * 4].chunks_exact(4) {
            let a = if solid { 255 } else { p[3] };
            let (r, b) = if bgr { (p[2], p[0]) } else { (p[0], p[2]) };
            // no colour is brighter than the pixel is there: what says otherwise is cut to it
            rgba.extend_from_slice(&[r.min(a), p[1].min(a), b.min(a), a]);
        }
    }
    Some(Told::At(x, y, Some(Look { rgba, width, height, hot })))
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
    /// The pointer as the stream last told of it, once it has told of one.
    pointer: Option<Pointer>,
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
    let (buffers, pointer) = (wanted_buffers(), wanted_pointer());
    let mut params = [buffers.as_ptr(), pointer.as_ptr()];
    unsafe { (s.api.stream_update_params)(s.stream, params.as_mut_ptr(), 2) };
}

unsafe extern "C" fn process(data: *mut c_void) {
    let s = unsafe { &mut *(data as *mut State) };
    // only the newest picture is of use: older ones that waited go straight back. What
    // they say of the pointer is read from each of them, since its look is told only once;
    // and a buffer that only tells of the pointer does not stand in for the picture that
    // came before it
    let mut newest: *mut Buffer = std::ptr::null_mut();
    let mut moved = false;
    loop {
        let b = unsafe { (s.api.stream_dequeue_buffer)(s.stream) };
        if b.is_null() {
            break;
        }
        if let Some(told) = unsafe { pointer_meta(b) }.and_then(read_pointer) {
            moved |= take_pointer(&mut s.pointer, told);
        }
        if unsafe { picture(b, s.format) }.is_none() {
            unsafe { (s.api.stream_queue_buffer)(s.stream, b) };
            continue;
        }
        if !newest.is_null() {
            unsafe { (s.api.stream_queue_buffer)(s.stream, newest) };
        }
        newest = b;
    }
    let raw = if newest.is_null() { None } else { unsafe { picture(newest, s.format) } };
    if !s.ended && (raw.is_some() || moved) {
        (s.on_frame)(raw.as_ref(), s.pointer.as_ref());
    }
    if !newest.is_null() {
        unsafe { (s.api.stream_queue_buffer)(s.stream, newest) };
    }
}

/// Takes in what a buffer says of the pointer; whether that changes anything to be seen.
fn take_pointer(pointer: &mut Option<Pointer>, told: Told) -> bool {
    match told {
        // a stream that never told of a pointer has it in its pictures, or has none
        Told::Away => pointer.as_mut().is_some_and(|p| std::mem::replace(&mut p.shown, false)),
        Told::At(x, y, look) => {
            let p = pointer.get_or_insert_with(Pointer::default);
            let mut moved = !p.shown || (p.x, p.y) != (x, y);
            (p.shown, p.x, p.y) = (true, x, y);
            if let Some(look) = look.filter(|l| *l != *p.look) {
                p.look = std::sync::Arc::new(look);
                moved = true;
            }
            moved
        }
    }
}

/// The memory a buffer sets aside for the pointer, if it does.
unsafe fn pointer_meta<'a>(buffer: *mut Buffer) -> Option<&'a [u8]> {
    unsafe {
        let buf = (*buffer).buffer;
        if buf.is_null() || (*buf).metas.is_null() {
            return None;
        }
        let metas = std::slice::from_raw_parts((*buf).metas, (*buf).n_metas as usize);
        let m = metas.iter().find(|m| m.kind == META_CURSOR && !m.data.is_null())?;
        Some(std::slice::from_raw_parts(m.data as *const u8, m.size as usize))
    }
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
            let mut state = Box::new(State { api, stream, format: None, streaming: false, ended: false, pointer: None, on_frame, on_end });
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

    /// What a buffer says of the pointer, as the library lays it out: the pointer itself,
    /// then, at `bitmap`, its look of `size` pixels with rows `stride` bytes apart.
    fn told(id: u32, at: (i32, i32), hot: (i32, i32), bitmap: u32, format: u32, size: (u32, u32), stride: i32, offset: u32, pixels: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        for v in [id, 0, at.0 as u32, at.1 as u32, hot.0 as u32, hot.1 as u32, bitmap] {
            b.extend_from_slice(&v.to_ne_bytes());
        }
        if bitmap as usize >= b.len() {
            b.resize(bitmap as usize, 0);
            for v in [format, size.0, size.1, stride as u32, offset] {
                b.extend_from_slice(&v.to_ne_bytes());
            }
            b.resize((bitmap as usize + offset as usize).max(b.len()), 0);
            b.extend_from_slice(pixels);
        }
        b
    }

    #[test]
    fn what_a_buffer_says_of_the_pointer_is_read() {
        // two pixels side by side, blue first, the second half there; rows of twelve bytes
        let pixels = [10, 20, 30, 255, 0, 0, 0, 0, 0, 0, 0, 0, 40, 50, 60, 128, 9, 9, 9, 9];
        let look = |bgr: bool| Look { rgba: if bgr { vec![30, 20, 10, 255, 60, 50, 40, 128] } else { vec![10, 20, 30, 255, 40, 50, 60, 128] }, width: 1, height: 2, hot: (3, 4) };
        let b = told(1, (-5, 700), (3, 4), 28, VIDEO_BGRA, (1, 2), 12, 20, &pixels);
        assert_eq!(read_pointer(&b), Some(Told::At(-5, 700, Some(look(true)))));
        let rgba = told(7, (-5, 700), (3, 4), 32, VIDEO_RGBA, (1, 2), 12, 24, &pixels);
        assert_eq!(read_pointer(&rgba), Some(Told::At(-5, 700, Some(look(false)))));
        // a format without the fourth byte is solid everywhere; a colour brighter than the
        // pixel is there is cut down to it
        let solid = told(1, (0, 0), (0, 0), 28, VIDEO_RGBX, (1, 1), 0, 20, &[200, 100, 50, 7]);
        assert_eq!(read_pointer(&solid), Some(Told::At(0, 0, Some(Look { rgba: vec![200, 100, 50, 255], width: 1, height: 1, hot: (0, 0) }))));
        let bright = told(1, (0, 0), (0, 0), 28, VIDEO_RGBA, (1, 1), 4, 20, &[200, 100, 50, 60]);
        assert_eq!(read_pointer(&bright), Some(Told::At(0, 0, Some(Look { rgba: vec![60, 60, 50, 60], width: 1, height: 1, hot: (0, 0) }))));
        // only where it is: its look stays what it was
        assert_eq!(read_pointer(&told(1, (8, 9), (0, 0), 0, 0, (0, 0), 0, 0, &[])), Some(Told::At(8, 9, None)));
        // not on the picture, and memory too small to say anything
        assert_eq!(read_pointer(&told(0, (8, 9), (0, 0), 0, 0, (0, 0), 0, 0, &[])), Some(Told::Away));
        assert_eq!(read_pointer(&b[..27]), None);
        assert_eq!(read_pointer(&[]), None);
    }

    #[test]
    fn a_look_that_is_not_all_there_is_never_read() {
        let pixels = [255u8; 2 * 2 * 4];
        let nothing = |b: &[u8]| assert_eq!(read_pointer(b), Some(Told::At(1, 2, Some(Look::default()))), "{b:?}");
        let good = told(1, (1, 2), (0, 0), 28, VIDEO_RGBA, (2, 2), 8, 20, &pixels);
        assert!(matches!(read_pointer(&good), Some(Told::At(1, 2, Some(l))) if l.width == 2 && l.rgba.len() == 16));
        // a byte short; rows closer than they are wide; sizes and places that lead outside
        nothing(&good[..good.len() - 1]);
        nothing(&told(1, (1, 2), (0, 0), 28, VIDEO_RGBA, (2, 2), 4, 20, &pixels));
        nothing(&told(1, (1, 2), (0, 0), 28, VIDEO_RGBA, (2, 3), 8, 20, &pixels));
        nothing(&told(1, (1, 2), (0, 0), 28, VIDEO_RGBA, (u32::MAX, u32::MAX), 8, 20, &pixels));
        nothing(&told(1, (1, 2), (0, 0), 28, VIDEO_RGBA, (2, 2), 8, 4000, &[]));
        // nothing in it, or pixels of a kind that is not read: a pointer that cannot be seen
        nothing(&told(1, (1, 2), (0, 0), 28, 0, (0, 0), 0, 0, &[]));
        nothing(&told(1, (1, 2), (0, 0), 28, 2, (2, 2), 8, 20, &pixels));
        // a look that is said to start before the end of the pointer itself, or past the
        // end of the memory: only where the pointer is
        let mut early = good.clone();
        early[24..28].copy_from_slice(&27u32.to_ne_bytes());
        assert_eq!(read_pointer(&early), Some(Told::At(1, 2, None)));
        early[24..28].copy_from_slice(&u32::MAX.to_ne_bytes());
        assert_eq!(read_pointer(&early), Some(Told::At(1, 2, None)));
        // bytes changed anywhere never break the program
        for at in 0..good.len() {
            for v in [0u8, 1, 0x7f, 0x80, 0xff] {
                let mut b = good.clone();
                b[at] = v;
                let _ = read_pointer(&b);
            }
        }
    }

    #[test]
    fn the_pointer_is_followed_from_one_buffer_to_the_next() {
        let look = || Look { rgba: vec![255; 4], width: 1, height: 1, hot: (0, 0) };
        let mut p = None;
        // a stream that says nothing of a pointer yet
        assert!(!take_pointer(&mut p, Told::Away));
        assert!(p.is_none());
        assert!(take_pointer(&mut p, Told::At(3, 4, Some(look()))));
        let first = p.as_ref().unwrap().look.clone();
        assert_eq!((p.as_ref().unwrap().shown, p.as_ref().unwrap().x, p.as_ref().unwrap().y, &*first), (true, 3, 4, &look()));
        // told again as it is, with the same look: nothing changes, and the look is the same one
        assert!(!take_pointer(&mut p, Told::At(3, 4, Some(look()))));
        assert!(!take_pointer(&mut p, Told::At(3, 4, None)));
        assert!(std::sync::Arc::ptr_eq(&first, &p.as_ref().unwrap().look));
        assert!(take_pointer(&mut p, Told::At(5, 4, None)));
        assert!(take_pointer(&mut p, Told::At(5, 4, Some(Look::default()))));
        assert!(!std::sync::Arc::ptr_eq(&first, &p.as_ref().unwrap().look));
        // away and back
        assert!(take_pointer(&mut p, Told::Away));
        assert!(!take_pointer(&mut p, Told::Away));
        assert!(!p.as_ref().unwrap().shown);
        assert!(take_pointer(&mut p, Told::At(5, 4, None)));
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
            Box::new(move |raw, pointer| {
                let pointer = pointer.map(|p| (p.shown, p.x, p.y, p.look.width, p.look.height, p.look.hot, p.look.rgba.iter().step_by(4).zip(p.look.rgba.iter().skip(3).step_by(4)).filter(|(r, a)| r > a).count()));
                // the pixel a little inside the pointer: the picture's own, if the pointer is not in it
                let under = raw.zip(pointer).and_then(|(raw, p)| raw.data.get((p.2 as usize + 6) * raw.stride + (p.1 as usize + 4) * 4..).map(|d| d[..4].to_vec()));
                let _ = tx.send(Ok((raw.map(|raw| (raw.width, raw.height, raw.stride, raw.bgr, raw.data[..4].to_vec())), pointer, under)));
            }),
            Box::new(move |why| {
                let _ = tx2.send(Err(why));
            }),
        )
        .unwrap();
        let secs = std::env::var("SKRINCHIK_TEST_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
        std::thread::sleep(std::time::Duration::from_secs(secs));
        drop(stream);
        let got: Vec<_> = rx.try_iter().collect();
        println!("{} pictures; first: {:?}", got.len(), got.first());
        if std::env::var_os("SKRINCHIK_TEST_ALL").is_some() {
            for g in &got {
                println!("{g:?}");
            }
        }
        assert!(got.iter().any(|g| g.is_ok()), "no picture came");
    }
}
