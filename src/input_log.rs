//! `start --log-input`: a sidecar log of the pointer, clicks and key presses
//! made during a recording, so `render` can redraw the cursor, ripple each
//! click, and zoom where the user worked.
//!
//! The log is polled, not hooked: the pointer position and button state
//! (and, for keys, only *when* one went down, never which) are read about 60
//! times a second. On X11 that is libX11, opened at run time so nothing new is
//! needed to build; on macOS it is CoreGraphics. Times count from the
//! recording's first frame: the delay before it is measured when the
//! recording ends (see [`Recorder::finish`]); `input_offset` on a clip fixes
//! what is left.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const POLL: Duration = Duration::from_millis(16);

/// What a log holds. Positions are in `screen` units, pixels on X11 and
/// points on macOS; `render` turns them into fractions of the screen.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct InputLog {
    pub version: u32,
    /// Width and height of the recorded screen, in the units of the positions.
    pub screen: [f64; 2],
    /// `[t, x, y]` each time the pointer moved.
    pub moves: Vec<[f64; 3]>,
    /// `[t, x, y]` each time a button went down.
    pub clicks: Vec<[f64; 3]>,
    /// The times a key went down.
    pub keys: Vec<f64>,
}

/// One reading of the pointer and keyboard.
struct Sample {
    x: f64,
    y: f64,
    button: bool,
    /// Keys that went down since the last reading.
    key_presses: usize,
}

/// The log beside a recording: `talk.mp4` → `talk.input.json`.
pub fn sidecar_path(video: &Path) -> PathBuf {
    video.with_extension("input.json")
}

/// Key presses this close to the end are the key that stopped the recording.
const STOP_KEY: f64 = 0.5;

/// A log being recorded on its own thread.
pub struct Recorder {
    stop: Arc<AtomicBool>,
    started: Instant,
    thread: JoinHandle<InputLog>,
}

impl Recorder {
    /// Start logging now; fails at once where the platform has no input to read.
    pub fn start() -> anyhow::Result<Self> {
        let mut probe = platform::Probe::open()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let started = Instant::now();
        let thread = std::thread::spawn(move || {
            let mut log = InputLog {
                version: 1,
                screen: probe.screen(),
                ..InputLog::default()
            };
            let mut was_down = false;
            let mut last = None;
            while !stopped.load(Ordering::Relaxed) {
                let t = (started.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
                if let Some(s) = probe.sample() {
                    if last != Some((s.x, s.y)) {
                        log.moves.push([t, s.x, s.y]);
                        last = Some((s.x, s.y));
                    }
                    if s.button && !was_down {
                        log.clicks.push([t, s.x, s.y]);
                    }
                    was_down = s.button;
                    log.keys.extend(std::iter::repeat_n(t, s.key_presses));
                }
                std::thread::sleep(POLL);
            }
            log
        });
        Ok(Self {
            stop,
            started,
            thread,
        })
    }

    /// Stop logging once ffmpeg has exited, and write the log beside `video`.
    ///
    /// The video ends when ffmpeg stops, but starts only once its devices
    /// open, after the log began: the log's span minus the video's length is
    /// that delay, and is taken off every time.
    pub fn finish(self, video: &Path) -> anyhow::Result<PathBuf> {
        let span = self.started.elapsed().as_secs_f64();
        self.stop.store(true, Ordering::Relaxed);
        let mut log = self
            .thread
            .join()
            .map_err(|_| anyhow::anyhow!("the input log stopped unexpectedly"))?;
        let length = crate::ffmpeg::probe_media(video)
            .ok()
            .and_then(|info| info.duration)
            .map_or(span, |d| d.as_secs_f64());
        align(&mut log, (span - length).max(0.0), span);
        let path = sidecar_path(video);
        std::fs::write(&path, serde_json::to_string(&log)?)?;
        Ok(path)
    }
}

/// Move the log's zero to the video's first frame, `delay` seconds after it
/// began, and drop the key presses at the very end of its `span`.
fn align(log: &mut InputLog, delay: f64, span: f64) {
    let shift = |t: f64| ((t - delay) * 1000.0).round() / 1000.0;
    // The pointer's last place before the first frame is where it starts.
    let before = log.moves.iter().rposition(|m| m[0] <= delay).unwrap_or(0);
    log.moves.drain(..before);
    for m in &mut log.moves {
        m[0] = shift(m[0]).max(0.0);
    }
    log.clicks.retain(|c| c[0] >= delay);
    for c in &mut log.clicks {
        c[0] = shift(c[0]);
    }
    log.keys.retain(|&t| t >= delay && t < span - STOP_KEY);
    for t in &mut log.keys {
        *t = shift(*t);
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::Sample;
    use std::ffi::{CStr, c_char, c_int, c_uint, c_ulong, c_void};

    type Display = c_void;
    type OpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut Display;
    type RootWindow = unsafe extern "C" fn(*mut Display) -> c_ulong;
    type QueryPointer = unsafe extern "C" fn(
        *mut Display,
        c_ulong,
        *mut c_ulong,
        *mut c_ulong,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_uint,
    ) -> c_int;
    type QueryKeymap = unsafe extern "C" fn(*mut Display, *mut c_char) -> c_int;
    type DisplaySize = unsafe extern "C" fn(*mut Display, c_int) -> c_int;
    type DefaultScreen = unsafe extern "C" fn(*mut Display) -> c_int;

    /// Buttons 1 to 3 (left, middle, right) in XQueryPointer's mask.
    const BUTTONS: c_uint = 0b111 << 8;

    pub struct Probe {
        display: *mut Display,
        root: c_ulong,
        query_pointer: QueryPointer,
        query_keymap: QueryKeymap,
        width: DisplaySize,
        height: DisplaySize,
        /// The screen `DISPLAY` names, the one x11grab records.
        screen: c_int,
        keys: [u8; 32],
    }

    // The display connection is used only by the logging thread it moves to.
    unsafe impl Send for Probe {}

    fn symbol<T>(lib: *mut c_void, name: &CStr) -> anyhow::Result<T> {
        let f = unsafe { libc::dlsym(lib, name.as_ptr()) };
        anyhow::ensure!(!f.is_null(), "libX11 has no {:?}", name);
        Ok(unsafe { std::mem::transmute_copy(&f) })
    }

    impl Probe {
        pub fn open() -> anyhow::Result<Self> {
            let unsupported = "--log-input reads the pointer from an X11 session; this one has no DISPLAY (Wayland is not supported).";
            anyhow::ensure!(std::env::var_os("DISPLAY").is_some(), unsupported);
            let lib = unsafe { libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_NOW) };
            anyhow::ensure!(
                !lib.is_null(),
                "--log-input needs libX11 (libX11.so.6). Install it: sudo apt install libx11-6"
            );
            let open: OpenDisplay = symbol(lib, c"XOpenDisplay")?;
            let root: RootWindow = symbol(lib, c"XDefaultRootWindow")?;
            let default_screen: DefaultScreen = symbol(lib, c"XDefaultScreen")?;
            let display = unsafe { open(std::ptr::null()) };
            anyhow::ensure!(!display.is_null(), unsupported);
            Ok(Self {
                display,
                root: unsafe { root(display) },
                query_pointer: symbol(lib, c"XQueryPointer")?,
                query_keymap: symbol(lib, c"XQueryKeymap")?,
                width: symbol(lib, c"XDisplayWidth")?,
                height: symbol(lib, c"XDisplayHeight")?,
                screen: unsafe { default_screen(display) },
                keys: [0; 32],
            })
        }

        pub fn screen(&self) -> [f64; 2] {
            unsafe {
                [
                    (self.width)(self.display, self.screen) as f64,
                    (self.height)(self.display, self.screen) as f64,
                ]
            }
        }

        pub fn sample(&mut self) -> Option<Sample> {
            let (mut root, mut child, mut mask) = (0, 0, 0);
            let (mut x, mut y, mut wx, mut wy) = (0, 0, 0, 0);
            let mut keys = [0u8; 32];
            unsafe {
                let on_screen = (self.query_pointer)(
                    self.display,
                    self.root,
                    &mut root,
                    &mut child,
                    &mut x,
                    &mut y,
                    &mut wx,
                    &mut wy,
                    &mut mask,
                );
                if on_screen == 0 {
                    return None;
                }
                (self.query_keymap)(self.display, keys.as_mut_ptr().cast());
            }
            let key_presses = keys
                .iter()
                .zip(self.keys)
                .map(|(now, before)| (now & !before).count_ones() as usize)
                .sum();
            self.keys = keys;
            Some(Sample {
                x: x as f64,
                y: y as f64,
                button: mask & BUTTONS != 0,
                key_presses,
            })
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::Sample;
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    struct CGRect {
        origin: CGPoint,
        size: CGPoint,
    }

    /// The state of the hardware, as every app sees it.
    const HID_STATE: i32 = 1;
    const KEY_DOWN: u32 = 10;
    /// A held key repeats faster than this (30 ms by default); people type
    /// slower. Repeats are not presses, as on X11.
    const REPEAT: f64 = 0.09;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreate(source: *const c_void) -> *const c_void;
        fn CGEventGetLocation(event: *const c_void) -> CGPoint;
        fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> CGRect;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
    }

    pub struct Probe {
        since_key: f64,
    }

    impl Probe {
        pub fn open() -> anyhow::Result<Self> {
            Ok(Self {
                since_key: unsafe { CGEventSourceSecondsSinceLastEventType(HID_STATE, KEY_DOWN) },
            })
        }

        /// The main display, the one `start` records, in points.
        pub fn screen(&self) -> [f64; 2] {
            let bounds = unsafe { CGDisplayBounds(CGMainDisplayID()) };
            [bounds.size.x, bounds.size.y]
        }

        pub fn sample(&mut self) -> Option<Sample> {
            let event = unsafe { CGEventCreate(std::ptr::null()) };
            if event.is_null() {
                return None;
            }
            let at = unsafe { CGEventGetLocation(event) };
            unsafe { CFRelease(event) };
            let button = (0..3).any(|b| unsafe { CGEventSourceButtonState(HID_STATE, b) });
            // The time since the last key press only falls when a new one
            // happens; it says nothing about which key.
            let since = unsafe { CGEventSourceSecondsSinceLastEventType(HID_STATE, KEY_DOWN) };
            let key_presses = usize::from(since < self.since_key && self.since_key >= REPEAT);
            self.since_key = since;
            Some(Sample {
                x: at.x,
                y: at.y,
                button,
                key_presses,
            })
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod platform {
    use super::Sample;

    pub struct Probe;

    impl Probe {
        pub fn open() -> anyhow::Result<Self> {
            anyhow::bail!("--log-input works on Linux (X11) and macOS only")
        }
        pub fn screen(&self) -> [f64; 2] {
            [0.0, 0.0]
        }
        pub fn sample(&mut self) -> Option<Sample> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The video starts 0.4s into the log: times move back by that, the
    /// pointer keeps its last place before, and the stop key is dropped.
    #[test]
    fn the_log_is_lined_up_with_the_first_frame() {
        let mut log = InputLog {
            version: 1,
            screen: [100.0, 100.0],
            moves: vec![[0.1, 1.0, 1.0], [0.3, 2.0, 2.0], [1.0, 3.0, 3.0]],
            clicks: vec![[0.2, 1.0, 1.0], [1.4, 3.0, 3.0]],
            keys: vec![0.3, 2.0, 4.8],
        };
        align(&mut log, 0.4, 5.0);
        assert_eq!(log.moves, [[0.0, 2.0, 2.0], [0.6, 3.0, 3.0]]);
        assert_eq!(log.clicks, [[1.0, 3.0, 3.0]]);
        assert_eq!(log.keys, [1.6]);
    }

    #[test]
    fn the_log_sits_beside_its_recording_and_reads_back() {
        assert_eq!(
            sidecar_path(Path::new("rec/talk.mp4")),
            Path::new("rec/talk.input.json")
        );
        let log = InputLog {
            version: 1,
            screen: [1920.0, 1080.0],
            moves: vec![[0.1, 10.0, 20.0]],
            clicks: vec![[0.5, 10.0, 20.0]],
            keys: vec![1.0],
        };
        let json = serde_json::to_string(&log).unwrap();
        assert_eq!(serde_json::from_str::<InputLog>(&json).unwrap(), log);
    }
}
