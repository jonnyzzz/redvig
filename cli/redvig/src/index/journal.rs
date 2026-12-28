//! What changed below a directory since an earlier moment, from the change journal of macOS (FSEvents).
//!
//! macOS keeps the state of 263 168 files in memory. In a larger repository, asking for the state of each file takes ten
//! times as long, however it is asked. The journal answers in about 15 ms.
//!
//! The journal is behind the disk by some milliseconds. So each query makes a file, and waits until the journal has it:
//! all that happened before is then known too. When anything is uncertain, the answer is `None`, and the caller compares
//! all files with the disk.
//!
//! One thing is not in the journal: what a program wrote to a file that it still holds open. It appears on closing.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

/// The journal needs longer than this only when it is very old or the machine is very busy.
const PATIENCE: Duration = Duration::from_millis(800);
/// More changes than this are not worth a look at each.
const MAX_EVENTS: usize = 50_000;

const MUST_SCAN: u32 = 0x1;
const USER_DROPPED: u32 = 0x2;
const KERNEL_DROPPED: u32 = 0x4;
const IDS_WRAPPED: u32 = 0x8;
const HISTORY_DONE: u32 = 0x10;
const ROOT_CHANGED: u32 = 0x20;
const MOUNT: u32 = 0x40;
const UNMOUNT: u32 = 0x80;
const CREATED: u32 = 0x100;
const REMOVED: u32 = 0x200;
const RENAMED: u32 = 0x800;
const IS_DIR: u32 = 0x2_0000;
/// Events were lost, or the tree is another one.
const UNSURE: u32 = USER_DROPPED | KERNEL_DROPPED | IDS_WRAPPED | ROOT_CHANGED | MOUNT | UNMOUNT;

const NO_DEFER: u32 = 0x2;
const WATCH_ROOT: u32 = 0x4;
const FILE_EVENTS: u32 = 0x10;
const UTF8: u32 = 0x0800_0100;

type Ref = *const c_void;
type Callback = extern "C" fn(Ref, *mut c_void, usize, *const *const c_char, *const u32, *const u64);

#[repr(C)]
struct StreamContext {
    version: isize,
    info: *mut c_void,
    retain: Ref,
    release: Ref,
    describe: Ref,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UuidBytes([u8; 16]);

/// The functions of the system, loaded only when they are needed: no other command pays for them.
struct Api {
    current_id: extern "C" fn() -> u64,
    uuid_for_device: extern "C" fn(i32) -> Ref,
    uuid_bytes: extern "C" fn(Ref) -> UuidBytes,
    string: extern "C" fn(Ref, *const u8, isize, u32, u8) -> Ref,
    array: extern "C" fn(Ref, *const Ref, isize, Ref) -> Ref,
    array_callbacks: Ref,
    release: extern "C" fn(Ref),
    create: extern "C" fn(Ref, Callback, *const StreamContext, Ref, u64, f64, u32) -> Ref,
    set_queue: extern "C" fn(Ref, Ref),
    start: extern "C" fn(Ref) -> u8,
    stop: extern "C" fn(Ref),
    invalidate: extern "C" fn(Ref),
    release_stream: extern "C" fn(Ref),
}
// The addresses of functions and of one constant.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dispatch_queue_create(label: *const c_char, attributes: Ref) -> Ref;
    fn dispatch_sync_f(queue: Ref, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_release(object: Ref);
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        const LAZY: c_int = 1;
        let path = c"/System/Library/Frameworks/CoreServices.framework/CoreServices";
        // SAFETY: a framework of the system; it stays loaded.
        let library = unsafe { dlopen(path.as_ptr(), LAZY) };
        let get = |name: &CStr| {
            // SAFETY: a valid handle and name.
            let address = if library.is_null() { std::ptr::null_mut() } else { unsafe { dlsym(library, name.as_ptr()) } };
            (!address.is_null()).then_some(address)
        };
        // SAFETY: the types are those of the headers of the SDK.
        unsafe {
            Some(Api {
                current_id: std::mem::transmute::<*mut c_void, extern "C" fn() -> u64>(get(c"FSEventsGetCurrentEventId")?),
                uuid_for_device: std::mem::transmute::<*mut c_void, extern "C" fn(i32) -> Ref>(get(c"FSEventsCopyUUIDForDevice")?),
                uuid_bytes: std::mem::transmute::<*mut c_void, extern "C" fn(Ref) -> UuidBytes>(get(c"CFUUIDGetUUIDBytes")?),
                string: std::mem::transmute::<*mut c_void, extern "C" fn(Ref, *const u8, isize, u32, u8) -> Ref>(get(
                    c"CFStringCreateWithBytes",
                )?),
                array: std::mem::transmute::<*mut c_void, extern "C" fn(Ref, *const Ref, isize, Ref) -> Ref>(get(c"CFArrayCreate")?),
                array_callbacks: get(c"kCFTypeArrayCallBacks")?,
                release: std::mem::transmute::<*mut c_void, extern "C" fn(Ref)>(get(c"CFRelease")?),
                create: std::mem::transmute::<
                    *mut c_void,
                    extern "C" fn(Ref, Callback, *const StreamContext, Ref, u64, f64, u32) -> Ref,
                >(get(c"FSEventStreamCreate")?),
                set_queue: std::mem::transmute::<*mut c_void, extern "C" fn(Ref, Ref)>(get(c"FSEventStreamSetDispatchQueue")?),
                start: std::mem::transmute::<*mut c_void, extern "C" fn(Ref) -> u8>(get(c"FSEventStreamStart")?),
                stop: std::mem::transmute::<*mut c_void, extern "C" fn(Ref)>(get(c"FSEventStreamStop")?),
                invalidate: std::mem::transmute::<*mut c_void, extern "C" fn(Ref)>(get(c"FSEventStreamInvalidate")?),
                release_stream: std::mem::transmute::<*mut c_void, extern "C" fn(Ref)>(get(c"FSEventStreamRelease")?),
            })
        }
    })
    .as_ref()
}

/// A moment in the journal of the volume that has a directory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Moment {
    /// Of the journal: another one has other numbers.
    pub journal: [u8; 16],
    /// Of the directory: device and number. Another directory can take its path.
    pub root: [u64; 2],
    pub event: u64,
}

/// Now. `None` when there is no journal, or `store` is on another volume.
pub fn now(root: &Path, store: &Path) -> Option<Moment> {
    let api = api()?;
    let (meta, other) = (fs::metadata(root).ok()?, fs::metadata(store).ok()?);
    if meta.dev() != other.dev() {
        return None;
    }
    let uuid = (api.uuid_for_device)(meta.dev() as i32);
    if uuid.is_null() {
        return None;
    }
    let journal = (api.uuid_bytes)(uuid).0;
    (api.release)(uuid);
    Some(Moment { journal, root: [meta.dev(), meta.ino()], event: (api.current_id)() })
}

/// A path relative to the root, and whether all below it can differ too.
pub type Event = (Vec<u8>, bool);

struct State {
    root: Vec<u8>,
    mark: Vec<u8>,
    seen: Mutex<Seen>,
    wake: Condvar,
}

impl Seen {
    fn done(&self) -> bool {
        self.unsure || self.marked && self.history
    }
}

#[derive(Default)]
struct Seen {
    events: Vec<Event>,
    /// The journal sends old events and new ones side by side: both must have come to their end.
    marked: bool,
    history: bool,
    unsure: bool,
}

extern "C" fn receive(_: Ref, info: *mut c_void, count: usize, paths: *const *const c_char, flags: *const u32, _: *const u64) {
    // SAFETY: `since` keeps the state until the queue is empty; the system gives `count` paths and flags.
    let (state, paths, flags) = unsafe {
        (&*info.cast::<State>(), std::slice::from_raw_parts(paths, count), std::slice::from_raw_parts(flags, count))
    };
    let mut seen = state.seen.lock().unwrap_or_else(|e| e.into_inner());
    // The events of one call are in no order: what happened before the mark can come after it.
    for (path, flags) in paths.iter().zip(flags) {
        if flags & HISTORY_DONE != 0 {
            seen.history = true;
            continue;
        }
        // SAFETY: a string of the system.
        let path = unsafe { CStr::from_ptr(*path) }.to_bytes();
        if path == state.mark {
            seen.marked = true;
        } else if flags & UNSURE != 0 || seen.events.len() > MAX_EVENTS {
            seen.unsure = true;
        } else if let Some(rest) = path.strip_prefix(&state.root[..])
            && (rest.is_empty() || rest[0] == b'/')
        {
            let below = flags & MUST_SCAN != 0 || (flags & IS_DIR != 0 && flags & (CREATED | REMOVED | RENAMED) != 0);
            let rest = rest.strip_prefix(b"/").unwrap_or(rest);
            seen.events.push((rest.strip_suffix(b"/").unwrap_or(rest).to_vec(), below));
        } else if flags & MUST_SCAN != 0 {
            // Above the root, or the directory with the mark.
            seen.unsure = true;
        }
    }
    if seen.done() {
        state.wake.notify_all();
    }
}

extern "C" fn nothing(_: *mut c_void) {}

struct Mark(PathBuf);
impl Drop for Mark {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// All that changed below `root` since a moment, and until this call. `root` is a real path.
pub fn since(root: &Path, store: &Path, then: &Moment) -> Option<Vec<Event>> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let api = api()?;
    // The journal has the real path of the mark, also when the home directory is behind a link.
    let store = &fs::canonicalize(store).ok()?;
    let mark = store.join(format!("mark-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let state = Box::new(State {
        root: root.as_os_str().as_bytes().to_vec(),
        mark: mark.as_os_str().as_bytes().to_vec(),
        seen: Mutex::default(),
        wake: Condvar::new(),
    });
    let context = StreamContext {
        version: 0,
        info: (&raw const *state).cast_mut().cast(),
        retain: std::ptr::null(),
        release: std::ptr::null(),
        describe: std::ptr::null(),
    };
    let string = |p: &Path| {
        let b = p.as_os_str().as_bytes();
        let s = (api.string)(std::ptr::null(), b.as_ptr(), b.len() as isize, UTF8, 0);
        (!s.is_null()).then_some(s)
    };
    let a = string(root)?;
    let Some(b) = string(store) else {
        (api.release)(a);
        return None;
    };
    let paths = (api.array)(std::ptr::null(), [a, b].as_ptr(), 2, api.array_callbacks);
    (api.release)(a);
    (api.release)(b);
    let stream =
        (api.create)(std::ptr::null(), receive, &raw const context, paths, then.event, 0.0, NO_DEFER | WATCH_ROOT | FILE_EVENTS);
    (api.release)(paths);
    if stream.is_null() {
        return None;
    }
    let label = CString::new("dev.redvig.journal").unwrap_or_default();
    // SAFETY: a new serial queue, released below.
    let queue = unsafe { dispatch_queue_create(label.as_ptr(), std::ptr::null()) };
    (api.set_queue)(stream, queue);
    let started = (api.start)(stream) != 0;
    let mark = Mark(mark);
    let made = started && fs::File::options().create_new(true).write(true).mode(0o600).open(&mark.0).is_ok();
    let mut sure = false;
    if made {
        let seen = state.seen.lock().unwrap_or_else(|e| e.into_inner());
        let (seen, _) = state.wake.wait_timeout_while(seen, PATIENCE, |s| !s.done()).unwrap_or_else(|e| e.into_inner());
        sure = seen.done() && !seen.unsure;
    }
    if started {
        (api.stop)(stream);
    }
    (api.invalidate)(stream);
    (api.release_stream)(stream);
    // SAFETY: waits for a call of `receive` that still runs; after it nobody uses the state.
    unsafe {
        dispatch_sync_f(queue, std::ptr::null_mut(), nothing);
        dispatch_release(queue);
    }
    let seen = state.seen.into_inner().unwrap_or_else(|e| e.into_inner());
    sure.then_some(seen.events)
}
