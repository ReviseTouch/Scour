//! GStreamer, looked up by name the first time a file is played. The window
//! links nothing of it: where it is missing, [`available`] is false and the
//! window still starts.
//!
//! `playbin` does everything a player does: it finds the decoders, hardware
//! ones included, and plays the sound through the desktop. Its pictures go
//! to an `appsink` behind a converter and a scaler, RGBA and no larger than
//! asked for, so a frame costs one copy.

mod wave;

pub(crate) use wave::waveform;

use super::{Command, Failure, Link, Missing};
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

type P = *mut c_void;

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *mut c_char,
}

/// `GstMiniObject` and the head of `GstMessage`, for `GST_MESSAGE_TYPE`,
/// which is a macro and has no function to call. Stable across 1.x.
#[repr(C)]
struct MiniObject {
    gtype: usize,
    refcount: c_int,
    lockstate: c_int,
    flags: c_uint,
    copy: P,
    dispose: P,
    free: P,
    priv_uint: c_uint,
    priv_pointer: P,
}

#[repr(C)]
struct Message {
    mini: MiniObject,
    kind: c_uint,
}

/// `GstMapInfo`, as `gstmemory.h` lays it out.
#[repr(C)]
struct MapInfo {
    memory: P,
    flags: c_int,
    data: *mut u8,
    size: usize,
    maxsize: usize,
    user_data: [P; 4],
    reserved: [P; 4],
}

const STATE_NULL: c_int = 1;
const STATE_PAUSED: c_int = 3;
const STATE_PLAYING: c_int = 4;
const FORMAT_TIME: c_int = 3;
const SEEK_FLUSH: c_int = 1 << 0;
const SEEK_KEY_UNIT: c_int = 1 << 2;
const MESSAGE_EOS: c_uint = 1 << 0;
const MESSAGE_ERROR: c_uint = 1 << 1;
const MESSAGE_ELEMENT: c_uint = 1 << 15;
const MESSAGE_ASYNC_DONE: c_uint = 1 << 21;
const MAP_READ: c_int = 1;
/// How long a wait for the next picture lasts: what paces the loop while
/// playing, so the thread never spins.
const TICK_NS: u64 = 20_000_000;

struct Api {
    factory_make: unsafe extern "C" fn(*const c_char, *const c_char) -> P,
    parse_bin: unsafe extern "C" fn(*const c_char, c_int, *mut *mut GError) -> P,
    bin_get_by_name: unsafe extern "C" fn(P, *const c_char) -> P,
    set_state: unsafe extern "C" fn(P, c_int) -> c_int,
    seek_simple: unsafe extern "C" fn(P, c_int, c_int, i64) -> c_int,
    query_position: unsafe extern "C" fn(P, c_int, *mut i64) -> c_int,
    query_duration: unsafe extern "C" fn(P, c_int, *mut i64) -> c_int,
    get_bus: unsafe extern "C" fn(P) -> P,
    pop_filtered: unsafe extern "C" fn(P, c_uint) -> P,
    parse_error: unsafe extern "C" fn(P, *mut *mut GError, *mut *mut c_char),
    mini_object_unref: unsafe extern "C" fn(P),
    object_unref: unsafe extern "C" fn(P),
    sample_get_buffer: unsafe extern "C" fn(P) -> P,
    sample_get_caps: unsafe extern "C" fn(P) -> P,
    caps_get_structure: unsafe extern "C" fn(P, c_uint) -> P,
    structure_get_int: unsafe extern "C" fn(P, *const c_char, *mut c_int) -> c_int,
    buffer_map: unsafe extern "C" fn(P, *mut MapInfo, c_int) -> c_int,
    buffer_unmap: unsafe extern "C" fn(P, *mut MapInfo),
    filename_to_uri: unsafe extern "C" fn(*const c_char, *mut *mut GError) -> *mut c_char,
    pull_sample: unsafe extern "C" fn(P, u64) -> P,
    pull_preroll: unsafe extern "C" fn(P, u64) -> P,
    object_set: unsafe extern "C" fn(P, *const c_char, ...),
    error_free: unsafe extern "C" fn(*mut GError),
    free: unsafe extern "C" fn(*mut c_void),
    missing: Option<Plugins>,
}

/// What `gst-plugins-base`'s utilities say about a missing plugin, and the
/// desktop's helper that installs one.
struct Plugins {
    is_missing: unsafe extern "C" fn(P) -> c_int,
    description: unsafe extern "C" fn(P) -> *mut c_char,
    installer_detail: unsafe extern "C" fn(P) -> *mut c_char,
    install_supported: unsafe extern "C" fn() -> c_int,
    install_sync: unsafe extern "C" fn(*const *const c_char, P) -> c_int,
    update_registry: unsafe extern "C" fn() -> c_int,
}

fn library(name: &CStr) -> Option<P> {
    // SAFETY: a library name, opened the ordinary way.
    let lib = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    (!lib.is_null()).then_some(lib)
}

/// # Safety
/// `T` must be the function's own type as the library's header gives it.
unsafe fn symbol<T: Copy>(lib: P, name: &CStr) -> Option<T> {
    assert_eq!(size_of::<T>(), size_of::<P>());
    // SAFETY: a symbol looked up by name in a library that is open.
    let s = unsafe { libc::dlsym(lib, name.as_ptr()) };
    // SAFETY: the caller names the type; a function pointer is pointer-sized.
    (!s.is_null()).then(|| unsafe { std::mem::transmute_copy::<P, T>(&s) })
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        let core = library(c"libgstreamer-1.0.so.0")?;
        let app = library(c"libgstapp-1.0.so.0")?;
        let gobject = library(c"libgobject-2.0.so.0")?;
        let glib = library(c"libglib-2.0.so.0")?;
        // SAFETY: each name with the type its header declares.
        unsafe {
            let init: unsafe extern "C" fn(*mut c_int, P, *mut *mut GError) -> c_int =
                symbol(core, c"gst_init_check")?;
            if init(
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
            {
                return None;
            }
            let missing = library(c"libgstpbutils-1.0.so.0").and_then(|pb| {
                let init: unsafe extern "C" fn() = symbol(pb, c"gst_pb_utils_init")?;
                init();
                Some(Plugins {
                    is_missing: symbol(pb, c"gst_is_missing_plugin_message")?,
                    description: symbol(pb, c"gst_missing_plugin_message_get_description")?,
                    installer_detail: symbol(
                        pb,
                        c"gst_missing_plugin_message_get_installer_detail",
                    )?,
                    install_supported: symbol(pb, c"gst_install_plugins_supported")?,
                    install_sync: symbol(pb, c"gst_install_plugins_sync")?,
                    update_registry: symbol(core, c"gst_update_registry")?,
                })
            });
            Some(Api {
                factory_make: symbol(core, c"gst_element_factory_make")?,
                parse_bin: symbol(core, c"gst_parse_bin_from_description")?,
                bin_get_by_name: symbol(core, c"gst_bin_get_by_name")?,
                set_state: symbol(core, c"gst_element_set_state")?,
                seek_simple: symbol(core, c"gst_element_seek_simple")?,
                query_position: symbol(core, c"gst_element_query_position")?,
                query_duration: symbol(core, c"gst_element_query_duration")?,
                get_bus: symbol(core, c"gst_element_get_bus")?,
                pop_filtered: symbol(core, c"gst_bus_pop_filtered")?,
                parse_error: symbol(core, c"gst_message_parse_error")?,
                mini_object_unref: symbol(core, c"gst_mini_object_unref")?,
                object_unref: symbol(core, c"gst_object_unref")?,
                sample_get_buffer: symbol(core, c"gst_sample_get_buffer")?,
                sample_get_caps: symbol(core, c"gst_sample_get_caps")?,
                caps_get_structure: symbol(core, c"gst_caps_get_structure")?,
                structure_get_int: symbol(core, c"gst_structure_get_int")?,
                buffer_map: symbol(core, c"gst_buffer_map")?,
                buffer_unmap: symbol(core, c"gst_buffer_unmap")?,
                filename_to_uri: symbol(core, c"gst_filename_to_uri")?,
                pull_sample: symbol(app, c"gst_app_sink_try_pull_sample")?,
                pull_preroll: symbol(app, c"gst_app_sink_try_pull_preroll")?,
                object_set: symbol(gobject, c"g_object_set")?,
                error_free: symbol(glib, c"g_error_free")?,
                free: symbol(glib, c"g_free")?,
                missing,
            })
        }
    })
    .as_ref()
}

pub(crate) fn available() -> bool {
    api().is_some()
}

pub(crate) fn install(detail: &str) -> bool {
    let Some(pb) = api().and_then(|a| a.missing.as_ref()) else {
        return false;
    };
    let Ok(detail) = CString::new(detail) else {
        return false;
    };
    // SAFETY: a NULL-ended list of one string; no install context.
    unsafe {
        if (pb.install_supported)() == 0 {
            return false;
        }
        let list = [detail.as_ptr(), std::ptr::null()];
        // GST_INSTALL_PLUGINS_SUCCESS is 0, PARTIAL_SUCCESS 2.
        let done = matches!(
            (pb.install_sync)(list.as_ptr(), std::ptr::null_mut()),
            0 | 2
        );
        if done {
            (pb.update_registry)();
        }
        done
    }
}

/// A `gchar*` GStreamer gave away, as a `String`, freed.
unsafe fn owned(api: &Api, s: *mut c_char) -> Option<String> {
    if s.is_null() {
        return None;
    }
    // SAFETY: a NUL-ended string GStreamer allocated.
    let out = unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned();
    // SAFETY: allocated with g_malloc, given to the caller.
    unsafe { (api.free)(s.cast()) };
    Some(out)
}

unsafe fn error_text(api: &Api, e: *mut GError) -> String {
    if e.is_null() {
        return String::new();
    }
    // SAFETY: a GError GStreamer filled; freed once read.
    unsafe {
        let text = if (*e).message.is_null() {
            String::new()
        } else {
            CStr::from_ptr((*e).message).to_string_lossy().into_owned()
        };
        (api.error_free)(e);
        text
    }
}

/// The pipeline and what is held of it, let go in order.
struct Pipeline {
    api: &'static Api,
    playbin: P,
    sink: P,
    bus: P,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        // SAFETY: each pointer is a reference this owns, or null.
        unsafe {
            (self.api.set_state)(self.playbin, STATE_NULL);
            for p in [self.sink, self.bus, self.playbin] {
                if !p.is_null() {
                    (self.api.object_unref)(p);
                }
            }
        }
    }
}

pub(crate) fn run(path: &Path, fit: (u32, u32), rx: &Receiver<Command>, link: &Link) {
    let Some(api) = api() else {
        link.fail(Failure::NoPlayer);
        return;
    };
    // SAFETY: every call below is GStreamer's, on objects this function owns.
    unsafe { play(api, path, fit, rx, link) }
}

unsafe fn play(
    api: &'static Api,
    path: &Path,
    fit: (u32, u32),
    rx: &Receiver<Command>,
    link: &Link,
) {
    use std::os::unix::ffi::OsStrExt;
    let Ok(file) = CString::new(path.as_os_str().as_bytes()) else {
        link.fail(Failure::Unreadable("a name with a NUL in it".into()));
        return;
    };
    // SAFETY: as `run` says, for this whole function.
    unsafe {
        let mut err = std::ptr::null_mut();
        let Some(uri) = owned(api, (api.filename_to_uri)(file.as_ptr(), &mut err)) else {
            link.fail(Failure::Unreadable(error_text(api, err)));
            return;
        };
        let playbin = (api.factory_make)(c"playbin".as_ptr(), std::ptr::null());
        if playbin.is_null() {
            // `playbin` is in gst-plugins-base: without it nothing plays.
            link.fail(Failure::NoPlayer);
            return;
        }
        let mut p = Pipeline {
            api,
            playbin,
            sink: std::ptr::null_mut(),
            bus: std::ptr::null_mut(),
        };
        let desc = format!(
            "videoconvert ! videoscale ! \
             video/x-raw,format=RGBA,pixel-aspect-ratio=1/1,width=[1,{}],height=[1,{}] ! \
             appsink name=frames max-buffers=2 drop=true",
            fit.0, fit.1
        );
        let desc = CString::new(desc).unwrap_or_default();
        let mut err = std::ptr::null_mut();
        let bin = (api.parse_bin)(desc.as_ptr(), 1, &mut err);
        if bin.is_null() {
            link.fail(Failure::Unreadable(error_text(api, err)));
            return;
        }
        p.sink = (api.bin_get_by_name)(bin, c"frames".as_ptr());
        let uri = CString::new(uri).unwrap_or_default();
        (api.object_set)(
            playbin,
            c"uri".as_ptr(),
            uri.as_ptr(),
            c"video-sink".as_ptr(),
            bin,
            std::ptr::null::<c_char>(),
        );
        p.bus = (api.get_bus)(playbin);
        if p.bus.is_null() {
            link.fail(Failure::NoPlayer);
            return;
        }
        // A file that cannot be opened says why on the bus, as an error.
        (api.set_state)(playbin, STATE_PAUSED);
        watch(&p, path, rx, link);
    }
}

/// Commands in, pictures and the clock out, until the player is dropped.
unsafe fn watch(p: &Pipeline, path: &Path, rx: &Receiver<Command>, link: &Link) {
    let api = p.api;
    let (mut playing, mut ended, mut opened) = (false, false, false);
    // A picture is owed while paused: the first one, and one after a seek.
    let mut owed = true;
    let mut missing: Option<Missing> = None;
    loop {
        let waiting = playing || owed || !opened;
        let command = if waiting {
            match rx.try_recv() {
                Ok(c) => Some(c),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        } else {
            // Nothing moves while paused: block until told.
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        };
        // SAFETY: the pipeline's own calls, on what it owns.
        unsafe {
            match command {
                Some(Command::Quit) => return,
                Some(Command::Play) => {
                    if ended {
                        (api.seek_simple)(p.playbin, FORMAT_TIME, SEEK_FLUSH | SEEK_KEY_UNIT, 0);
                        ended = false;
                    }
                    (api.set_state)(p.playbin, STATE_PLAYING);
                    playing = true;
                }
                Some(Command::Pause) => {
                    (api.set_state)(p.playbin, STATE_PAUSED);
                    playing = false;
                }
                Some(Command::Seek(to)) => {
                    let ns = i64::try_from(to.as_nanos()).unwrap_or(i64::MAX);
                    (api.seek_simple)(p.playbin, FORMAT_TIME, SEEK_FLUSH | SEEK_KEY_UNIT, ns);
                    ended = false;
                    owed = !playing;
                }
                Some(Command::Mute(m)) => (api.object_set)(
                    p.playbin,
                    c"mute".as_ptr(),
                    c_int::from(m),
                    std::ptr::null::<c_char>(),
                ),
                None => {}
            }

            // What the bus has said since. **One mask for all of it**: a
            // pop filtered by type throws away what does not match, and the
            // error went with the element messages read before it.
            loop {
                let m = (api.pop_filtered)(
                    p.bus,
                    MESSAGE_ELEMENT | MESSAGE_ERROR | MESSAGE_EOS | MESSAGE_ASYNC_DONE,
                );
                if m.is_null() {
                    break;
                }
                let kind = (*m.cast::<Message>()).kind;
                if kind == MESSAGE_ELEMENT {
                    if let Some(pb) = &api.missing
                        && (pb.is_missing)(m) != 0
                    {
                        missing = Some(Missing {
                            what: owned(api, (pb.description)(m)).unwrap_or_default(),
                            install: owned(api, (pb.installer_detail)(m)),
                        });
                    }
                } else if kind == MESSAGE_ERROR {
                    let (mut e, mut debug) = (std::ptr::null_mut(), std::ptr::null_mut());
                    (api.parse_error)(m, &mut e, &mut debug);
                    let _ = owned(api, debug);
                    let text = error_text(api, e);
                    (api.mini_object_unref)(m);
                    link.fail(match missing.take() {
                        Some(m) => Failure::NoCodec(m),
                        None => Failure::Unreadable(text),
                    });
                    return;
                } else if kind == MESSAGE_EOS {
                    (api.set_state)(p.playbin, STATE_PAUSED);
                    (playing, ended) = (false, true);
                } else if kind == MESSAGE_ASYNC_DONE {
                    // Opened, or a seek while paused has settled: the picture
                    // it stopped on is in the sink already, or there is none.
                    let was_open = opened;
                    opened = true;
                    if owed {
                        if !p.sink.is_null()
                            && let Some(f) = take(api, (api.pull_preroll)(p.sink, 0))
                        {
                            link.picture(f.0, f.1, f.2);
                        }
                        owed = false;
                    }
                    if !was_open
                        && !link.has_video()
                        && crate::fallback::can_decode_video(path)
                        && let Some(miss) = missing.take()
                    {
                        (api.mini_object_unref)(m);
                        link.fail(Failure::NoCodec(miss));
                        return;
                    }
                }
                (api.mini_object_unref)(m);
            }

            // The next picture, waited for a tick: what paces this loop.
            // **A sink with no stream behind it does not wait**: a sound file
            // has no picture, and its appsink answered at once, a core spun.
            if playing && !p.sink.is_null() {
                let asked = std::time::Instant::now();
                match take(api, (api.pull_sample)(p.sink, TICK_NS)) {
                    Some(f) => link.picture(f.0, f.1, f.2),
                    None => {
                        std::thread::sleep(
                            Duration::from_nanos(TICK_NS).saturating_sub(asked.elapsed()),
                        );
                    }
                }
            } else if waiting {
                std::thread::sleep(Duration::from_nanos(TICK_NS));
            }

            let (mut at, mut length) = (0i64, -1i64);
            (api.query_position)(p.playbin, FORMAT_TIME, &mut at);
            let known = (api.query_duration)(p.playbin, FORMAT_TIME, &mut length) != 0;
            let shown = missing.clone();
            link.update(|s| {
                s.ready = opened;
                s.playing = playing;
                s.ended = ended;
                s.position = Duration::from_nanos(at.max(0) as u64);
                if known && length > 0 {
                    s.duration = Some(Duration::from_nanos(length as u64));
                }
                s.missing = shown;
            });
        }
    }
}

/// A sample's picture, copied out, and the sample let go.
unsafe fn take(api: &Api, sample: P) -> Option<(u32, u32, Vec<u8>)> {
    if sample.is_null() {
        return None;
    }
    // SAFETY: a sample GStreamer handed over; unreferenced once read.
    unsafe {
        let out = picture(api, sample);
        (api.mini_object_unref)(sample);
        out
    }
}

unsafe fn picture(api: &Api, sample: P) -> Option<(u32, u32, Vec<u8>)> {
    // SAFETY: the caps and the buffer belong to the sample, which is held.
    unsafe {
        let caps = (api.sample_get_caps)(sample);
        if caps.is_null() {
            return None;
        }
        let s = (api.caps_get_structure)(caps, 0);
        let (mut w, mut h) = (0, 0);
        if s.is_null()
            || (api.structure_get_int)(s, c"width".as_ptr(), &mut w) == 0
            || (api.structure_get_int)(s, c"height".as_ptr(), &mut h) == 0
            || w <= 0
            || h <= 0
        {
            return None;
        }
        let buffer = (api.sample_get_buffer)(sample);
        if buffer.is_null() {
            return None;
        }
        let mut map: MapInfo = std::mem::zeroed();
        if (api.buffer_map)(buffer, &mut map, MAP_READ) == 0 {
            return None;
        }
        // RGBA rows are four-byte aligned already, so tightly packed.
        let need = w as usize * h as usize * 4;
        let out = (map.size >= need && !map.data.is_null())
            .then(|| std::slice::from_raw_parts(map.data, need).to_vec());
        (api.buffer_unmap)(buffer, &mut map);
        out.map(|rgba| (w as u32, h as u32, rgba))
    }
}
