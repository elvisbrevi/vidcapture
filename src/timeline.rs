//! Timeline: the JSON document `vidcapture render` reads, and its validation.
//!
//! A timeline is written by a person or an agent, so every problem is reported
//! as an [`Issue`] with a code, the JSON path of the field, and a hint, and all
//! issues are collected in one pass rather than stopping at the first.
//!
//! Times on the timeline (`text`, `bars`, `effects`, and `audio.at`) are
//! measured from the start of the rendered video. A clip's `from`/`to` and an
//! audio file's `from`/`to` pick the part of their *source* that is used.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::cli::{parse_ffmpeg_color, parse_timespec};
use crate::input_log::{self, InputLog};

// ---------------------------------------------------------------------------
// The document as written
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineSpec {
    pub size: Option<String>,
    pub fps: Option<u32>,
    pub background: Option<BackgroundSpec>,
    pub frame: Option<FrameSpec>,
    pub font: Option<String>,
    #[serde(default)]
    pub fonts: Vec<PathBuf>,
    pub clips: Vec<ClipSpec>,
    #[serde(default)]
    pub text: Vec<TextSpec>,
    #[serde(default)]
    pub bars: Vec<BarSpec>,
    #[serde(default)]
    pub audio: Vec<AudioSpec>,
    #[serde(default)]
    pub effects: Vec<EffectSpec>,
    #[serde(default)]
    pub snap_to_beats: bool,
}

/// A time value: a timespec string (`"1.5s"`, `"00:01:02"`) or a number of
/// seconds.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum TimeSpec {
    Seconds(f64),
    Text(String),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum BackgroundSpec {
    Color(String),
    Fill(FillSpec),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FillSpec {
    pub gradient: Option<Vec<String>>,
    pub angle: Option<f64>,
    pub image: Option<PathBuf>,
    pub aurora: Option<Vec<String>>,
}

/// `"none"`, or the window a clip is shown in.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FrameSpec {
    Style(String),
    Window(WindowSpec),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowSpec {
    pub style: Option<String>,
    pub padding: Option<f64>,
    pub radius: Option<u32>,
    pub shadow: Option<ShadowSpec>,
    pub border: Option<String>,
    pub titlebar: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShadowSpec {
    pub blur: Option<u32>,
    pub opacity: Option<f64>,
    pub offset: Option<[i32; 2]>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipSpec {
    pub id: Option<String>,
    pub frame: Option<FrameSpec>,
    pub source: Option<PathBuf>,
    pub color: Option<String>,
    pub from: Option<TimeSpec>,
    pub to: Option<TimeSpec>,
    pub length: Option<TimeSpec>,
    pub fit: Option<String>,
    pub zoom: Option<ZoomSpec>,
    pub transition: Option<TransitionSpec>,
    pub volume: Option<f64>,
    pub speed: Option<SpeedSpec>,
    pub cursor: Option<String>,
    pub input_offset: Option<f64>,
}

/// One rate, or a ramp of rates from source times.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum SpeedSpec {
    One(f64),
    Ramp(Vec<RampSpec>),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RampSpec {
    pub at: TimeSpec,
    pub rate: f64,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum ZoomSpec {
    Auto(String),
    Keys(Vec<ZoomKeySpec>),
    /// `{"auto": true, "fallback": "center-of-change"}`, read loosely so a
    /// mistake in it is reported at its path.
    Options(serde_json::Map<String, serde_json::Value>),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoomKeySpec {
    pub at: TimeSpec,
    pub scale: Option<f64>,
    pub center: Option<[f64; 2]>,
    pub over: Option<TimeSpec>,
    pub ease: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionSpec {
    #[serde(rename = "type")]
    pub kind: String,
    pub length: Option<TimeSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextSpec {
    pub text: String,
    pub from: Option<TimeSpec>,
    pub to: Option<TimeSpec>,
    pub length: Option<TimeSpec>,
    pub preset: Option<String>,
    pub animate: Option<String>,
    pub position: Option<String>,
    pub color: Option<String>,
    pub accent: Option<String>,
    pub size: Option<u32>,
    pub font: Option<String>,
    pub weight: Option<String>,
    pub case: Option<String>,
    pub letter_spacing: Option<f64>,
    pub line_height: Option<f64>,
    pub stroke: Option<StrokeSpec>,
    pub shadow: Option<TextShadowSpec>,
    pub highlight: Option<String>,
    pub marker: Option<String>,
    pub radius: Option<f64>,
    pub offset: Option<[f64; 2]>,
    pub exit: Option<String>,
    pub sfx: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrokeSpec {
    pub color: Option<String>,
    pub width: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextShadowSpec {
    pub color: Option<String>,
    pub blur: Option<f64>,
    pub offset: Option<[f64; 2]>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarSpec {
    pub from: Option<TimeSpec>,
    pub to: Option<TimeSpec>,
    pub length: Option<TimeSpec>,
    pub color: Option<BarColorSpec>,
    pub position: Option<String>,
    pub height: Option<u32>,
    pub animate: Option<String>,
    pub direction: Option<String>,
    pub over: Option<TimeSpec>,
    pub accent: Option<AccentSpec>,
}

/// One color, or two blended from the bar's outer edge to its inner one.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum BarColorSpec {
    One(String),
    Gradient(Vec<String>),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccentSpec {
    pub color: Option<String>,
    pub width: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioSpec {
    pub source: Option<PathBuf>,
    pub sfx: Option<String>,
    pub at: Option<TimeSpec>,
    pub from: Option<TimeSpec>,
    pub to: Option<TimeSpec>,
    pub length: Option<TimeSpec>,
    pub volume: Option<f64>,
    pub fade_in: Option<TimeSpec>,
    pub fade_out: Option<TimeSpec>,
    #[serde(rename = "loop", default)]
    pub looped: bool,
    #[serde(default)]
    pub duck: bool,
    pub bpm: Option<f64>,
    pub first_beat: Option<TimeSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSpec {
    #[serde(rename = "type")]
    pub kind: String,
    pub from: Option<TimeSpec>,
    pub to: Option<TimeSpec>,
    pub length: Option<TimeSpec>,
    pub strength: Option<f64>,
    pub fade_in: Option<TimeSpec>,
    pub fade_out: Option<TimeSpec>,
    pub frequency: Option<f64>,
    pub preset: Option<String>,
    pub lut: Option<PathBuf>,
    pub rect: Option<[f64; 4]>,
    pub radius: Option<f64>,
    pub sfx: Option<String>,
}

// ---------------------------------------------------------------------------
// The validated timeline
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Timeline {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub background: String,
    /// A gradient or image behind framed and letterboxed clips, instead of
    /// `background`.
    pub backdrop: Option<Backdrop>,
    pub font: String,
    /// Font files for the text, loaded besides the installed fonts.
    pub fonts: Vec<PathBuf>,
    /// The same files read, to measure text.
    pub faces: Vec<crate::font::Font>,
    pub clips: Vec<Clip>,
    pub texts: Vec<Text>,
    pub bars: Vec<Bar>,
    pub audio: Vec<AudioLayer>,
    pub effects: Vec<Effect>,
    /// What `snap_to_beats` moved: the field's path, and its time before
    /// and after.
    pub snapped: Vec<(String, Duration, Duration)>,
}

impl Timeline {
    /// Length of the rendered video: every clip, less the overlap of each
    /// transition.
    pub fn duration(&self) -> Duration {
        self.clips.iter().fold(Duration::ZERO, |total, clip| {
            total + clip.length - clip.transition.map_or(Duration::ZERO, |t| t.length)
        })
    }

    /// Where each clip sits on the rendered video: `(start, end, visible_from,
    /// visible_to)`. A clip starts and ends in the middle of its transitions,
    /// where the eye sees the cut, so consecutive clips' spans meet exactly.
    pub fn spans(&self) -> Vec<(Duration, Duration, Duration, Duration)> {
        let incoming = |i: usize| {
            self.clips
                .get(i)
                .and_then(|c| c.transition)
                .map_or(Duration::ZERO, |t| t.length)
        };
        let mut from = Duration::ZERO;
        self.clips
            .iter()
            .enumerate()
            .map(|(i, clip)| {
                from -= incoming(i);
                let to = from + clip.length;
                let span = (from + incoming(i) / 2, to - incoming(i + 1) / 2, from, to);
                from = to;
                span
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Backdrop {
    /// Colors evenly spread along `angle` (CSS degrees: 0 points up, 90 right).
    Gradient {
        colors: Vec<AssColor>,
        angle: f64,
    },
    /// A gradient that turns slowly through the whole video.
    Aurora(Vec<AssColor>),
    Image(PathBuf),
}

/// The window a clip is shown in: its footage with rounded corners and a
/// shadow, inset from the frame's edges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Margin around the window, as a fraction of the frame's shorter side.
    pub padding: f64,
    pub radius: u32,
    pub shadow_blur: u32,
    pub shadow_opacity: f64,
    pub shadow_offset: (i32, i32),
    pub border: Option<AssColor>,
    pub titlebar: Option<Titlebar>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Titlebar {
    /// A dark bar with the three window buttons of macOS.
    Macos,
    Plain,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClipInput {
    Video {
        path: PathBuf,
        start: Duration,
        has_audio: bool,
        /// Frame size of the source, as it is displayed.
        size: Option<(u32, u32)>,
    },
    Image {
        path: PathBuf,
        /// Frame size of the image, when ffprobe could read it.
        size: Option<(u32, u32)>,
    },
    Color {
        color: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Contain,
    Cover,
}

#[derive(Debug, Clone)]
pub struct Clip {
    /// Name that times elsewhere on the timeline refer to (`"chat.start+0.3"`).
    pub id: Option<String>,
    pub input: ClipInput,
    /// The window the clip is shown in; `None` fills the frame as before.
    pub frame: Option<Frame>,
    pub length: Duration,
    pub fit: Fit,
    /// `"zoom": "auto"`: keyframes still to be worked out from the footage.
    pub auto_zoom: bool,
    /// With no activity to zoom into, drift slowly toward what changed.
    pub zoom_fallback: bool,
    pub zoom: Vec<ZoomKey>,
    /// How this clip joins the one before it. Never set on the first clip.
    pub transition: Option<Transition>,
    pub volume: f64,
    /// Playback rates of a video clip as `(source seconds from the clip's
    /// start, rate)`, the first at 0: 2 plays that stretch in half the time.
    /// `length` is already the rendered length.
    pub speed: Vec<(f64, f64)>,
    /// The `start --log-input` log beside a video source, if there is one.
    pub pointer: Option<Pointer>,
}

/// A video's input log and how to draw it.
#[derive(Debug, Clone)]
pub struct Pointer {
    pub log: InputLog,
    pub cursor: Cursor,
    /// Seconds added to the log's times to line them up with the video.
    pub offset: f64,
    /// Where `render` wrote the cursor's ASS document for this clip.
    pub ass: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cursor {
    Show,
    HideIdle,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZoomKey {
    /// When the move starts, measured from the start of the clip.
    pub at: Duration,
    /// How long the move takes to reach `scale` and `center`.
    pub over: Duration,
    pub scale: f64,
    /// Point of the frame kept in view, as fractions of width and height.
    /// `None` keeps the previous center.
    pub center: Option<(f64, f64)>,
    pub ease: Ease,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ease {
    Linear,
    Smooth,
    Snap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transition {
    pub kind: &'static str,
    pub length: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub text: String,
    pub start: Duration,
    pub length: Duration,
    pub preset: Preset,
    pub animate: Animate,
    /// ASS alignment (numpad layout) overriding the preset's.
    pub align: Option<u8>,
    /// `&HBBGGRR&`-ready colors, already converted from `#RRGGBB`.
    pub color: Option<AssColor>,
    pub accent: Option<AssColor>,
    pub size: Option<u32>,
    pub font: Option<String>,
    /// CSS-style weight: 400 regular, 700 bold, 900 black.
    pub weight: Option<u16>,
    /// Extra space between letters, as a fraction of the font size.
    pub letter_spacing: Option<f64>,
    /// Distance between lines, as a multiple of the font size.
    pub line_height: Option<f64>,
    /// Outline color and width in pixels.
    pub stroke: Option<(AssColor, f64)>,
    pub shadow: Option<TextShadow>,
    /// Color of the words written between `**`.
    pub highlight: Option<AssColor>,
    /// Color of a marker stroke swept behind the words between `**`.
    pub marker: Option<AssColor>,
    /// Corner radius in pixels of the box of a boxed preset.
    pub radius: Option<f64>,
    /// Centered in the bar on this edge (`bar-top`, `bar-bottom`).
    pub bar: Option<BarPosition>,
    /// Shift from the anchor, as fractions of the frame.
    pub offset: (f64, f64),
    pub exit: Exit,
}

/// A soft shadow drawn as a blurred copy of the text, under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextShadow {
    pub color: AssColor,
    pub blur: f64,
    pub offset: (f64, f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Fade,
    None,
    SlideDown,
    SlideLeft,
    Pop,
    Blur,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Hero,
    Title,
    Subtitle,
    LowerThird,
    Caption,
    Kicker,
    /// Two lines in one item: a kicker-sized line over a hero-sized one.
    Split,
    /// Two lines: a big number over a small label.
    Stat,
    /// A small boxed tag above a centered title, such as "NEW".
    Badge,
}

impl Preset {
    /// Where the preset sits by default, as an ASS alignment (numpad layout).
    pub fn align(self) -> u8 {
        match self {
            Preset::Hero | Preset::Title | Preset::Split | Preset::Stat => 5,
            Preset::Subtitle | Preset::Caption => 2,
            Preset::LowerThird => 1,
            Preset::Kicker | Preset::Badge => 8,
        }
    }

    /// Distance from the top or bottom edge, as a fraction of the height.
    pub fn margin_y(self) -> f64 {
        match self {
            Preset::Subtitle => 0.3,
            Preset::LowerThird => 0.12,
            Preset::Caption => 0.07,
            Preset::Badge => 0.33,
            _ => 0.08,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Animate {
    None,
    Fade,
    Pop,
    SlideUp,
    SlideLeft,
    Typewriter,
    Glitch,
    Focus,
    ZoomOut,
    /// One word after another.
    Words,
    /// Rises from behind a line just under it.
    MaskReveal,
    /// The first number in the text counts up from 0.
    Counter,
    /// Letters rise in one after another.
    CharsUp,
    /// Crosses the frame from right to left for the whole text.
    Ticker,
}

/// A color in ASS's byte order: blue, green, red, plus alpha where 0 is
/// opaque.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub alpha: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub start: Duration,
    pub length: Duration,
    pub color: String,
    /// Outer and inner edge colors, instead of `color`.
    pub gradient: Option<[AssColor; 2]>,
    pub position: BarPosition,
    pub height: u32,
    pub animate: BarAnimate,
    /// How long the entrance and exit take; `None` picks from the length.
    pub over: Option<Duration>,
    /// A line along the inner edge: color and width in pixels.
    pub accent: Option<(String, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarAnimate {
    None,
    /// Sweeps in from the left and out to the right.
    Slide,
    /// Sweeps in from the right and out to the left.
    SlideRight,
    /// Grows from its edge and shrinks back.
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarPosition {
    Top,
    Center,
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioLayer {
    pub input: AudioInput,
    /// Where the layer starts on the timeline.
    pub at: Duration,
    /// How long the layer plays, already cut to the end of the timeline.
    pub length: Duration,
    pub volume: f64,
    pub fade_in: Duration,
    pub fade_out: Duration,
    /// Lower this layer whenever any non-ducked sound plays.
    pub duck: bool,
    /// Its beat: when one falls on the timeline (seconds, maybe before 0)
    /// and seconds between beats. From `bpm`, and always on `beat`.
    pub beats: Option<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AudioInput {
    File {
        path: PathBuf,
        start: Duration,
        looped: bool,
    },
    Sfx(Sfx),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sfx {
    Whoosh,
    Hit,
    Boom,
    Riser,
    Click,
    SwooshReverse,
    Glitch,
    Pop,
    Typing,
    RiseShort,
    Beat,
}

impl Sfx {
    /// The length a sound effect plays for when the timeline gives none;
    /// `None` plays to the end of the video.
    pub fn natural_length(self) -> Option<Duration> {
        let ms = match self {
            Sfx::Whoosh => 700,
            Sfx::Hit => 800,
            Sfx::Boom => 1800,
            Sfx::Riser => 2000,
            Sfx::Click => 80,
            Sfx::SwooshReverse => 700,
            Sfx::Glitch => 350,
            Sfx::Pop => 150,
            Sfx::Typing => 1200,
            Sfx::RiseShort => 800,
            Sfx::Beat => return None,
        };
        Some(Duration::from_millis(ms))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    pub kind: EffectKind,
    pub start: Duration,
    pub length: Duration,
    /// 0..1: how strong the effect is; 1 is the effect as it always was.
    pub strength: f64,
    pub fade_in: Duration,
    pub fade_out: Duration,
    /// Shake speed, 1 normal.
    pub frequency: f64,
    pub grade: Option<Grade>,
    /// Spotlight: the lit rectangle (fractions x, y, w, h) and corner radius.
    pub spot: Option<([f64; 4], f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Grade {
    Lut(PathBuf),
    TealOrange,
    Warm,
    Cool,
    Contrast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectKind {
    Glitch,
    Shake,
    Flash,
    Vignette,
    Grain,
    Blur,
    Mono,
    /// A quick 1 → 1.04 → 1 zoom of the whole frame.
    ZoomPunch,
    Chromatic,
    LightLeak,
    MotionBlur,
    ColorGrade,
    Spotlight,
}

// ---------------------------------------------------------------------------
// Names accepted in the document
// ---------------------------------------------------------------------------

pub const PRESETS: &[(&str, Preset)] = &[
    ("hero", Preset::Hero),
    ("title", Preset::Title),
    ("subtitle", Preset::Subtitle),
    ("lower-third", Preset::LowerThird),
    ("caption", Preset::Caption),
    ("kicker", Preset::Kicker),
    ("split", Preset::Split),
    ("stat", Preset::Stat),
    ("badge", Preset::Badge),
];

pub const ANIMATIONS: &[(&str, Animate)] = &[
    ("none", Animate::None),
    ("fade", Animate::Fade),
    ("pop", Animate::Pop),
    ("slide-up", Animate::SlideUp),
    ("slide-left", Animate::SlideLeft),
    ("typewriter", Animate::Typewriter),
    ("glitch", Animate::Glitch),
    ("focus", Animate::Focus),
    ("zoom-out", Animate::ZoomOut),
    ("scale-down", Animate::ZoomOut),
    ("blur-in", Animate::Focus),
    ("words", Animate::Words),
    ("mask-reveal", Animate::MaskReveal),
    ("counter", Animate::Counter),
    ("chars-up", Animate::CharsUp),
    ("ticker", Animate::Ticker),
];

pub const EXITS: &[(&str, Exit)] = &[
    ("fade", Exit::Fade),
    ("none", Exit::None),
    ("slide-down", Exit::SlideDown),
    ("slide-left", Exit::SlideLeft),
    ("pop", Exit::Pop),
    ("blur", Exit::Blur),
];

pub const WEIGHTS: &[(&str, u16)] = &[("regular", 400), ("bold", 700), ("black", 900)];

pub const GRADES: &[(&str, Grade)] = &[
    ("teal-orange", Grade::TealOrange),
    ("warm", Grade::Warm),
    ("cool", Grade::Cool),
    ("contrast", Grade::Contrast),
];

pub const POSITIONS: &[(&str, u8)] = &[
    ("bottom-left", 1),
    ("bottom", 2),
    ("bottom-right", 3),
    ("left", 4),
    ("center", 5),
    ("right", 6),
    ("top-left", 7),
    ("top", 8),
    ("top-right", 9),
];

pub const SFX: &[(&str, Sfx)] = &[
    ("whoosh", Sfx::Whoosh),
    ("hit", Sfx::Hit),
    ("boom", Sfx::Boom),
    ("riser", Sfx::Riser),
    ("click", Sfx::Click),
    ("swoosh-reverse", Sfx::SwooshReverse),
    ("glitch", Sfx::Glitch),
    ("pop", Sfx::Pop),
    ("typing", Sfx::Typing),
    ("rise-short", Sfx::RiseShort),
    ("beat", Sfx::Beat),
];

pub const EFFECTS: &[(&str, EffectKind)] = &[
    ("glitch", EffectKind::Glitch),
    ("shake", EffectKind::Shake),
    ("flash", EffectKind::Flash),
    ("vignette", EffectKind::Vignette),
    ("grain", EffectKind::Grain),
    ("blur", EffectKind::Blur),
    ("mono", EffectKind::Mono),
    ("zoom-punch", EffectKind::ZoomPunch),
    ("chromatic", EffectKind::Chromatic),
    ("light-leak", EffectKind::LightLeak),
    ("motion-blur", EffectKind::MotionBlur),
    ("color-grade", EffectKind::ColorGrade),
    ("spotlight", EffectKind::Spotlight),
];

/// `xfade` transitions offered by name. A subset of ffmpeg's list, picked to
/// read well in a trailer.
pub const TRANSITIONS: &[&str] = &[
    "fade",
    "fadeblack",
    "fadewhite",
    "dissolve",
    "wipeleft",
    "wiperight",
    "wipeup",
    "wipedown",
    "slideleft",
    "slideright",
    "slideup",
    "slidedown",
    "circleopen",
    "circleclose",
    "radial",
    "pixelize",
    "zoomin",
    "smoothleft",
    "smoothright",
];

const EASES: &[(&str, Ease)] = &[
    ("smooth", Ease::Smooth),
    ("linear", Ease::Linear),
    ("snap", Ease::Snap),
];

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp"];

const DEFAULT_SIZE: (u32, u32) = (1920, 1080);
const DEFAULT_FPS: u32 = 30;
const DEFAULT_FONT: &str = "Arial";
const DEFAULT_ZOOM_OVER: Duration = Duration::from_millis(500);
const DEFAULT_TRANSITION: Duration = Duration::from_millis(500);
const MAX_ZOOM: f64 = 6.0;
/// Reading time of a text: a base plus a per-word share, in seconds.
const READ_BASE: f64 = 1.2;
const READ_PER_WORD: f64 = 0.3;
/// Share of a vertical video's height, from the bottom, under a feed's
/// buttons and captions.
const FEED_UI_HEIGHT: f64 = 0.2;
/// `atempo` takes 0.5 to 100 in one filter.
/// Fraction of the frame on each side outside the safe zone.
const SAFE_MARGIN: f64 = 0.05;
const MIN_SPEED: f64 = 0.5;
const MAX_SPEED: f64 = 8.0;
const MAX_TIME: Duration = Duration::from_secs(24 * 3600);
/// ffmpeg's `xfade` refuses longer transitions.
const MAX_TRANSITION: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

/// One problem with a timeline, in a shape an agent can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub code: &'static str,
    /// JSON path of the field, e.g. `clips[2].zoom[0].at`.
    pub path: String,
    pub message: String,
    pub hint: String,
}

impl Issue {
    pub fn new(
        code: &'static str,
        path: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code,
            path: path.into(),
            message: message.into(),
            hint: hint.into(),
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "code": self.code,
            "path": self.path,
            "message": self.message,
            "hint": self.hint,
        })
    }
}

/// What the timeline needs to know about a media file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaInfo {
    pub duration: Option<Duration>,
    pub has_audio: bool,
    pub size: Option<(u32, u32)>,
}

/// Parse a timeline document. A JSON syntax error or a field of the wrong
/// type becomes a single `invalid_json` issue.
pub fn parse(json: &str) -> Result<TimelineSpec, Issue> {
    serde_json::from_str(json).map_err(|e| {
        Issue::new(
            "invalid_json",
            format!("line {}, column {}", e.line(), e.column()),
            e.to_string(),
            "Fix the JSON. `vidcapture render --schema` prints every field the timeline accepts.",
        )
    })
}

/// Validate a parsed timeline into one the renderer can use.
///
/// Relative paths resolve against `base_dir`, the directory of the timeline
/// file. `probe` reports a media file's duration, audio, and frame size.
pub fn resolve(
    spec: TimelineSpec,
    base_dir: &Path,
    probe: &dyn Fn(&Path) -> Result<MediaInfo, String>,
) -> Result<Timeline, Vec<Issue>> {
    let mut issues = Vec::new();
    let snap = spec.snap_to_beats;

    if spec.clips.is_empty() {
        issues.push(Issue::new(
            "no_clips",
            "clips",
            "The timeline has no clips.",
            "Add at least one clip: {\"source\": \"demo.mp4\"} or {\"color\": \"#000000\", \"length\": \"2s\"}.",
        ));
    }

    let mut first_video_size = None;
    let mut clips = Vec::new();
    let mut ids: Vec<&str> = Vec::new();
    for (i, clip) in spec.clips.iter().enumerate() {
        let Some(id) = clip.id.as_deref() else {
            continue;
        };
        let path = format!("clips[{}].id", i);
        if id == "end"
            || id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            issues.push(Issue::new(
                "invalid_clip_id",
                path,
                format!("Invalid clip id '{}'.", id),
                "Use letters, digits, '_' and '-', e.g. \"chat\"; \"end\" is reserved.",
            ));
        } else if ids.contains(&id) {
            issues.push(Issue::new(
                "duplicate_clip_id",
                path,
                format!("Another clip already has the id '{}'.", id),
                "Give every clip its own id.",
            ));
        } else {
            ids.push(id);
        }
    }
    let ids: Vec<Option<String>> = spec.clips.iter().map(|c| c.id.clone()).collect();
    let frame = spec
        .frame
        .and_then(|f| resolve_frame(f, "frame", &mut issues));
    for (i, mut clip) in spec.clips.into_iter().enumerate() {
        let path = format!("clips[{}]", i);
        let clip_frame = match clip.frame.take() {
            Some(f) => resolve_frame(f, &format!("{}.frame", path), &mut issues),
            None => frame,
        };
        if let Some(c) = resolve_clip(
            clip,
            i,
            &path,
            base_dir,
            probe,
            &mut issues,
            &mut first_video_size,
        ) {
            clips.push(Clip {
                id: ids[i].clone(),
                // A color card is the background itself: nothing to frame.
                frame: clip_frame.filter(|_| !matches!(c.input, ClipInput::Color { .. })),
                ..c
            });
        }
    }

    let (width, height) = match &spec.size {
        Some(size) => parse_size(size).unwrap_or_else(|| {
            issues.push(Issue::new(
                "invalid_size",
                "size",
                format!("Invalid size: '{}'.", size),
                "Use WIDTHxHEIGHT with even numbers, e.g. \"1920x1080\" or \"1080x1920\" for vertical.",
            ));
            DEFAULT_SIZE
        }),
        None => first_video_size.map(|(w, h): (u32, u32)| (w & !1, h & !1)).unwrap_or(DEFAULT_SIZE),
    };
    let fps = match spec.fps {
        Some(f) if (1..=120).contains(&f) => f,
        Some(f) => {
            issues.push(Issue::new(
                "invalid_fps",
                "fps",
                format!("Invalid fps: {}.", f),
                "Use a frame rate from 1 to 120, e.g. 30.",
            ));
            DEFAULT_FPS
        }
        None => DEFAULT_FPS,
    };
    let (background, backdrop) = match spec.background {
        None => ("black".to_string(), None),
        Some(BackgroundSpec::Color(c)) => (color(&c, "background", &mut issues), None),
        Some(BackgroundSpec::Fill(fill)) => (
            "black".to_string(),
            resolve_backdrop(fill, base_dir, &mut issues),
        ),
    };

    // A transition overlaps two clips, so it must fit inside both: inside the
    // previous clip after that clip's own incoming transition.
    if issues.is_empty() {
        let (mut prev_len, mut prev_in) = (Duration::ZERO, Duration::ZERO);
        for (i, clip) in clips.iter().enumerate() {
            let incoming = clip.transition.map_or(Duration::ZERO, |t| t.length);
            if clip.transition.is_some()
                && (incoming.is_zero()
                    || incoming > MAX_TRANSITION
                    || incoming >= clip.length
                    || incoming + prev_in >= prev_len)
            {
                issues.push(Issue::new(
                    "invalid_transition_length",
                    format!("clips[{}].transition.length", i),
                    format!(
                        "A {}ms transition does not fit between a {}ms clip and a {}ms clip.",
                        incoming.as_millis(),
                        prev_len.as_millis(),
                        clip.length.as_millis()
                    ),
                    "Make it shorter than both clips (and their other transitions), and at most 60s.",
                ));
            }
            (prev_len, prev_in) = (clip.length, incoming);
        }
    }

    let (mut fonts, mut faces) = (Vec::new(), Vec::new());
    for (i, f) in spec.fonts.into_iter().enumerate() {
        let file = base_dir.join(f);
        let ext = file
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !file.is_file() || !["ttf", "otf", "ttc"].contains(&ext.as_str()) {
            issues.push(Issue::new(
                "invalid_font_file",
                format!("fonts[{}]", i),
                format!("Not a font file: {}", file.display()),
                "List .ttf, .otf or .ttc files, relative to the timeline's folder; refer to them by family name in `font`.",
            ));
        } else if fonts
            .iter()
            .any(|f: &PathBuf| f.file_name() == file.file_name())
        {
            issues.push(Issue::new(
                "invalid_font_file",
                format!("fonts[{}]", i),
                format!("Another font file has the name {}.", file.display()),
                "Rename one: the fonts are loaded from one folder.",
            ));
        } else {
            faces.extend(crate::font::Font::load(&file));
            fonts.push(file);
        }
    }
    let font = spec.font;
    if let Some(f) = &font
        && (f.trim().is_empty() || f.contains(','))
    {
        issues.push(Issue::new(
            "invalid_font",
            "font",
            format!("Invalid font '{}'.", f),
            "One installed font family name, without commas, e.g. \"Inter\".",
        ));
    }

    // With a broken clip the length is unknown: skip the end-of-video checks
    // rather than report every window as past it.
    let clips_ok = !clips.is_empty() && issues.is_empty();
    let (duration, spans) = if clips_ok {
        let t = Timeline {
            width,
            height,
            fps,
            background: String::new(),
            backdrop: None,
            font: String::new(),
            fonts: vec![],
            faces: vec![],
            clips: clips.clone(),
            texts: vec![],
            bars: vec![],
            audio: vec![],
            effects: vec![],
            snapped: vec![],
        };
        let spans = t.spans().iter().map(|s| (s.0, s.1)).collect();
        (t.duration(), Some(spans))
    } else {
        (Duration::MAX, None)
    };
    let clock = Clock {
        duration,
        ids: &ids,
        spans,
    };

    let (mut texts, mut text_paths) = (Vec::new(), Vec::new());
    let mut cues = Vec::new();
    for (i, mut t) in spec.text.into_iter().enumerate() {
        let path = format!("text[{}]", i);
        let sound = t.sfx.take();
        if let Some(t) = resolve_text(t, &path, &clock, &mut issues) {
            if let Some(name) = sound {
                let auto = match t.animate {
                    Animate::Pop => Some(Sfx::Pop),
                    Animate::Typewriter => Some(Sfx::Typing),
                    Animate::Glitch => Some(Sfx::Glitch),
                    Animate::SlideUp | Animate::SlideLeft => Some(Sfx::Whoosh),
                    _ => None,
                };
                let chars = if t.highlight.is_some() || t.marker.is_some() {
                    t.text.replace("**", "")
                } else {
                    t.text.clone()
                };
                // Typing lasts as long as the letters take to appear.
                let typing =
                    typing_step(t.length, chars.chars().count()) * chars.chars().count() as u32;
                cues.extend(
                    cue(&name, auto, t.start, typing, &path, duration, &mut issues)
                        .map(|c| (format!("{}.sfx", path), c)),
                );
            }
            let family = t
                .font
                .as_deref()
                .or(font.as_deref())
                .unwrap_or(DEFAULT_FONT);
            let measures = t.radius.is_some()
                || t.marker.is_some()
                || matches!(t.animate, Animate::CharsUp | Animate::Ticker);
            if measures && crate::font::face(&faces, family, 400).is_none() {
                issues.push(Issue::new(
                    "needs_font_file",
                    path.clone(),
                    format!("radius, marker, chars-up and ticker measure the text, and no file in `fonts` that vidcapture can read is the family '{}'.", family),
                    "Add the font's .ttf or .otf to the timeline's `fonts` and name its family in `font`.",
                ));
            }
            texts.push(t);
            text_paths.push(path);
        }
    }

    let mut bars = Vec::new();
    for (i, b) in spec.bars.into_iter().enumerate() {
        let path = format!("bars[{}]", i);
        let Some((start, length)) = window(&path, b.from, b.to, b.length, &clock, &mut issues)
        else {
            continue;
        };
        let position = match b.position.as_deref().unwrap_or("bottom") {
            "top" => BarPosition::Top,
            "center" => BarPosition::Center,
            "bottom" => BarPosition::Bottom,
            other => {
                issues.push(Issue::new(
                    "invalid_position",
                    format!("{}.position", path),
                    format!("Unknown bar position '{}'.", other),
                    "Use top, center, or bottom.",
                ));
                continue;
            }
        };
        let right = match b.direction.as_deref() {
            None | Some("left") => false,
            Some("right") => true,
            Some(other) => {
                issues.push(Issue::new(
                    "invalid_animate",
                    format!("{}.direction", path),
                    format!("Unknown slide direction '{}'.", other),
                    "Use left (in from the left, the default) or right.",
                ));
                continue;
            }
        };
        if right && b.animate.as_deref() != Some("slide") {
            issues.push(Issue::new(
                "invalid_animate",
                format!("{}.direction", path),
                "direction only applies to a slide animation.",
                "Set animate to slide, or remove direction.",
            ));
            continue;
        }
        let animate = match (b.animate.as_deref().unwrap_or("none"), right) {
            ("none", false) => BarAnimate::None,
            ("slide", false) => BarAnimate::Slide,
            ("slide", true) => BarAnimate::SlideRight,
            ("close", false) if position != BarPosition::Center => BarAnimate::Close,
            (other, _) => {
                issues.push(Issue::new(
                    "invalid_animate",
                    format!("{}.animate", path),
                    format!("Bar animation '{}' does not apply here.", other),
                    "Use none, slide (direction left or right), or close on a top or bottom bar.",
                ));
                continue;
            }
        };
        let over = time(b.over.as_ref(), &format!("{}.over", path), &mut issues);
        if over.is_some_and(|o| o * 2 > length) || (over.is_some() && animate == BarAnimate::None) {
            issues.push(Issue::new(
                "invalid_animate",
                format!("{}.over", path),
                "`over` times the entrance and the exit, so it needs an animation and at most half the bar's length.".to_string(),
                "Set animate, or a shorter over.",
            ));
        }
        let color_path = format!("{}.color", path);
        let (solid, gradient) = match b.color {
            None => (color("black@0.6", &color_path, &mut issues), None),
            Some(BarColorSpec::One(c)) => (color(&c, &color_path, &mut issues), None),
            Some(BarColorSpec::Gradient(c)) if c.len() == 2 => {
                let outer = ass_color(&c[0], &color_path, &mut issues);
                let inner = ass_color(&c[1], &color_path, &mut issues);
                (String::new(), outer.zip(inner).map(|(o, i)| [o, i]))
            }
            Some(BarColorSpec::Gradient(_)) => {
                issues.push(Issue::new(
                    "invalid_color",
                    color_path,
                    "A bar gradient has two colors.",
                    "From the outer edge to the inner one: [\"#000000\", \"#000000@0\"].",
                ));
                continue;
            }
        };
        let accent = b.accent.map(|a| {
            let c = a.color.as_deref().unwrap_or("#ffffff");
            (
                color(c, &format!("{}.accent.color", path), &mut issues),
                a.width.unwrap_or(3).clamp(1, 40),
            )
        });
        let height_px = b.height.unwrap_or(height / 10).clamp(1, height);
        bars.push(Bar {
            start,
            length,
            color: solid,
            gradient,
            position,
            height: height_px,
            animate,
            over,
            accent,
        });
    }

    for (t, path) in texts.iter().zip(&text_paths) {
        if let Some(edge) = t.bar
            && !bars.iter().any(|b| {
                b.position == edge && b.start <= t.start && t.start + t.length <= b.start + b.length
            })
        {
            issues.push(Issue::new(
                "no_bar_for_text",
                format!("{}.position", path),
                "No bar on that edge covers this text's whole time.",
                "Add a bar at that position from before the text to after it, or position the text elsewhere.",
            ));
        }
    }

    let mut audio = Vec::new();
    for (i, a) in spec.audio.into_iter().enumerate() {
        if let Some(layer) = resolve_audio(
            a,
            &format!("audio[{}]", i),
            base_dir,
            probe,
            &clock,
            &mut issues,
        ) {
            audio.push(layer);
        }
    }

    let mut effects = Vec::new();
    for (i, mut e) in spec.effects.into_iter().enumerate() {
        let path = format!("effects[{}]", i);
        let sound = e.sfx.take();
        let kind = lookup(
            EFFECTS,
            &e.kind,
            &format!("{}.type", path),
            "invalid_effect",
            "effect",
            &mut issues,
        );
        let w = window(&path, e.from, e.to, e.length, &clock, &mut issues);
        let (Some(kind), Some((start, length))) = (kind, w) else {
            continue;
        };
        let before = issues.len();
        let mut bad = |ok: bool, field: &str, message: String, hint: &str| {
            if !ok {
                issues.push(Issue::new(
                    "invalid_effect_option",
                    format!("{}.{}", path, field),
                    message,
                    hint,
                ));
            }
        };
        let strength = e.strength.unwrap_or(1.0);
        bad(
            (0.0..=1.0).contains(&strength),
            "strength",
            format!("strength {} is out of range.", strength),
            "0 to 1; 1 is the full effect.",
        );
        let frequency = e.frequency.unwrap_or(1.0);
        bad(
            e.frequency.is_none()
                || (kind == EffectKind::Shake && (0.1..=5.0).contains(&frequency)),
            "frequency",
            format!("frequency {} does not apply here.", frequency),
            "Shake only: 0.1 to 5, 1 is normal.",
        );
        let graded = e.preset.is_some() || e.lut.is_some();
        let grade = match (kind, e.preset.as_deref(), e.lut) {
            (EffectKind::ColorGrade, Some(p), None) => {
                GRADES.iter().find(|g| g.0 == p).map(|g| g.1.clone())
            }
            (EffectKind::ColorGrade, None, Some(lut)) => {
                let file = base_dir.join(lut);
                let cube = file
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("cube"));
                bad(
                    file.is_file() && cube,
                    "lut",
                    format!("Not a .cube file: {}", file.display()),
                    "A 3D LUT in .cube format, relative to the timeline's folder.",
                );
                Some(Grade::Lut(file))
            }
            _ => None,
        };
        bad(
            if kind == EffectKind::ColorGrade { grade.is_some() } else { !graded },
            "preset",
            "color-grade takes one `preset` (teal-orange, warm, cool, contrast) or one `lut` file; other effects take neither.".into(),
            "Give color-grade a preset or a lut.",
        );
        let spot = e.rect.map(|r| (r, e.radius.unwrap_or(24.0)));
        let in_frame = |r: &[f64; 4]| {
            r.iter().all(|v| (0.0..=1.0).contains(v))
                && r[0] + r[2] <= 1.0
                && r[1] + r[3] <= 1.0
                && r[2] > 0.0
                && r[3] > 0.0
        };
        bad(
            (kind == EffectKind::Spotlight) == spot.as_ref().is_some_and(|s| in_frame(&s.0)),
            "rect",
            "spotlight needs a `rect` inside the frame; other effects take none.".into(),
            "[x, y, width, height] as fractions of the frame: [0.6, 0.1, 0.3, 0.2].",
        );
        bad(
            e.radius.is_none()
                || (kind == EffectKind::Spotlight
                    && (0.0..=500.0).contains(&e.radius.unwrap_or(0.0))),
            "radius",
            "radius is for spotlight, 0 to 500 pixels.".into(),
            "Remove it, or use it on a spotlight.",
        );
        let fade_in = time(
            e.fade_in.as_ref(),
            &format!("{}.fade_in", path),
            &mut issues,
        )
        .unwrap_or_default();
        let fade_out = time(
            e.fade_out.as_ref(),
            &format!("{}.fade_out", path),
            &mut issues,
        )
        .unwrap_or_default();
        if kind == EffectKind::ZoomPunch && fade_in + fade_out > Duration::ZERO {
            issues.push(Issue::new(
                "invalid_effect_option",
                format!("{}.fade_in", path),
                "A zoom-punch eases in and out by itself.",
                "Remove fade_in and fade_out; set its length instead.",
            ));
        }
        if fade_in + fade_out > length {
            issues.push(Issue::new(
                "invalid_effect_option",
                format!("{}.fade_in", path),
                "fade_in and fade_out together are longer than the effect.",
                "Shorten them, or lengthen the effect.",
            ));
        }
        if let Some(name) = sound {
            let auto = match kind {
                EffectKind::Glitch => Some(Sfx::Glitch),
                EffectKind::ZoomPunch => Some(Sfx::Hit),
                EffectKind::Shake => Some(Sfx::Boom),
                _ => None,
            };
            cues.extend(
                cue(&name, auto, start, length, &path, duration, &mut issues)
                    .map(|c| (format!("{}.sfx", path), c)),
            );
        }
        if issues.len() == before {
            effects.push(Effect {
                kind,
                start,
                length,
                strength,
                fade_in,
                fade_out,
                frequency,
                grade,
                spot,
            });
        }
    }

    let mut audio_paths: Vec<String> = (0..audio.len()).map(|i| format!("audio[{}]", i)).collect();
    for (path, layer) in cues {
        audio_paths.push(path);
        audio.push(layer);
    }
    let grid = audio.iter().find_map(|a| a.beats);
    if snap && grid.is_none() {
        issues.push(Issue::new(
            "no_beat_grid",
            "snap_to_beats",
            "snap_to_beats needs a beat to snap to.",
            "Give the music layer a `bpm` and `first_beat` (`vidcapture beats music.mp3` prints them), or add the `beat` sound.",
        ));
    }

    if !issues.is_empty() {
        return Err(issues);
    }
    let mut timeline = Timeline {
        width,
        height,
        fps,
        background,
        backdrop,
        font: font.unwrap_or_else(|| DEFAULT_FONT.to_string()),
        fonts,
        faces,
        clips,
        texts,
        bars,
        audio,
        effects,
        snapped: vec![],
    };
    if let Some(grid) = grid.filter(|_| snap) {
        snap_to_beats(&mut timeline, grid, &audio_paths);
    }
    Ok(timeline)
}

/// The beat of `grid` (a beat's time, seconds between beats) within a
/// quarter beat of `t`, unless `t` is on it already.
fn nearest_beat(grid: (f64, f64), t: Duration) -> Option<Duration> {
    let (origin, period) = grid;
    let t = t.as_secs_f64();
    let beat = origin + ((t - origin) / period).round() * period;
    ((beat - t).abs() <= period / 4.0 && (beat - t).abs() > 0.0005 && beat >= 0.0)
        .then(|| Duration::from_secs_f64(beat))
}

/// Move cuts, then the starts of texts, effects and sound effects, onto the
/// nearest beat. A cut moves by changing the length of the clip before it
/// (a video clip only gets shorter, as its source may end): what starts
/// after the cut moves with it, and what ends at or after it stretches,
/// except sounds and the layer that gives the beat. A text or effect keeps
/// its end; a sound effect its length, and a riser or reversed swoosh lands
/// its end on the beat.
fn snap_to_beats(t: &mut Timeline, grid: (f64, f64), audio_paths: &[String]) {
    let grid_layer = t.audio.iter().position(|a| a.beats.is_some());
    // Beds and songs that played to the end keep playing to the new end.
    let old_end = t.duration();
    let to_end: Vec<bool> = t
        .audio
        .iter()
        .map(|a| {
            a.at + a.length == old_end
                && matches!(
                    a.input,
                    AudioInput::File { .. } | AudioInput::Sfx(Sfx::Beat)
                )
        })
        .collect();
    for i in 0..t.clips.len().saturating_sub(1) {
        let cut = t.spans()[i].1;
        let Some(beat) = nearest_beat(grid, cut) else {
            continue;
        };
        let clip = &t.clips[i];
        let transitions = clip.transition.map_or(Duration::ZERO, |x| x.length)
            + t.clips[i + 1]
                .transition
                .map_or(Duration::ZERO, |x| x.length);
        let length = (clip.length + beat).saturating_sub(cut);
        if (beat > cut && matches!(clip.input, ClipInput::Video { .. })) || length <= transitions {
            continue;
        }
        t.clips[i].length = length;
        // Anything from the earlier of the old cut and the beat on moves
        // with the cut, so nothing is left between them squeezed to nothing.
        let from = cut.min(beat);
        let moved = |start: &mut Duration, len: &mut Duration, stretch: bool| {
            if *start >= from {
                *start = (*start + beat).saturating_sub(cut);
            } else if stretch && *start + *len >= cut {
                *len = (*len + beat).saturating_sub(cut);
            }
        };
        for x in &mut t.texts {
            moved(&mut x.start, &mut x.length, true);
        }
        for x in &mut t.bars {
            moved(&mut x.start, &mut x.length, true);
        }
        for x in &mut t.effects {
            moved(&mut x.start, &mut x.length, true);
        }
        for (k, x) in t.audio.iter_mut().enumerate() {
            if Some(k) != grid_layer {
                moved(&mut x.at, &mut x.length, false);
            }
        }
        t.snapped.push((format!("clips[{}].end", i), cut, beat));
    }

    let end = t.duration();
    for (x, _) in t.audio.iter_mut().zip(&to_end).filter(|(_, e)| **e) {
        x.length = end.saturating_sub(x.at);
    }
    let snap = |path: String,
                start: &mut Duration,
                len: &mut Duration,
                keep_end: bool,
                snapped: &mut Vec<_>| {
        let old_end = *start + *len;
        if let Some(beat) =
            nearest_beat(grid, *start).filter(|b| *b < end && (!keep_end || *b < old_end))
        {
            snapped.push((path, *start, beat));
            *start = beat;
            if keep_end {
                *len = old_end - beat;
            }
        }
        *len = (*len).min(end.saturating_sub(*start));
    };
    for (k, x) in t.texts.iter_mut().enumerate() {
        snap(
            format!("text[{}].from", k),
            &mut x.start,
            &mut x.length,
            true,
            &mut t.snapped,
        );
    }
    for (k, x) in t.effects.iter_mut().enumerate() {
        snap(
            format!("effects[{}].from", k),
            &mut x.start,
            &mut x.length,
            true,
            &mut t.snapped,
        );
    }
    for (k, x) in t.audio.iter_mut().enumerate() {
        let path = format!("{}.at", audio_paths[k]);
        let builds = matches!(
            x.input,
            AudioInput::Sfx(Sfx::Riser | Sfx::RiseShort | Sfx::SwooshReverse)
        );
        if Some(k) == grid_layer || !matches!(x.input, AudioInput::Sfx(_)) {
            x.length = x.length.min(end.saturating_sub(x.at));
        } else if builds {
            // A riser lands on the beat: its end moves there.
            let landing = nearest_beat(grid, x.at + x.length)
                .filter(|b| *b <= end && *b >= x.length)
                .map(|b| b - x.length);
            if let Some(at) = landing {
                t.snapped.push((path, x.at, at));
                x.at = at;
            }
            x.length = x.length.min(end.saturating_sub(x.at));
        } else if let Some(&(_, _, to)) = audio_paths[k]
            .strip_suffix(".sfx")
            .and_then(|owner| t.snapped.iter().find(|m| m.0 == format!("{owner}.from")))
        {
            // A text's or effect's own sound goes where it went.
            t.snapped.push((path, x.at, to));
            x.at = to;
            x.length = x.length.min(end.saturating_sub(x.at));
        } else if audio_paths[k].ends_with(".sfx") {
            x.length = x.length.min(end.saturating_sub(x.at));
        } else {
            snap(path, &mut x.at, &mut x.length, false, &mut t.snapped);
        }
    }
    for x in &mut t.bars {
        x.length = x.length.min(end.saturating_sub(x.start));
    }
    // Shorter windows keep their fades inside them.
    for x in &mut t.audio {
        x.fade_in = x.fade_in.min(x.length);
        x.fade_out = x.fade_out.min(x.length);
    }
    for x in &mut t.effects {
        let fades = x.fade_in + x.fade_out;
        if fades > x.length {
            let k = x.length.as_secs_f64() / fades.as_secs_f64();
            (x.fade_in, x.fade_out) = (x.fade_in.mul_f64(k), x.fade_out.mul_f64(k));
        }
    }
}

/// A window frame, or `None` for `"none"`.
fn resolve_frame(spec: FrameSpec, path: &str, issues: &mut Vec<Issue>) -> Option<Frame> {
    let w = match spec {
        FrameSpec::Style(s) if s == "none" => return None,
        FrameSpec::Style(s) if s == "window" => WindowSpec {
            style: None,
            padding: None,
            radius: None,
            shadow: None,
            border: None,
            titlebar: None,
        },
        FrameSpec::Style(s) => {
            issues.push(Issue::new(
                "invalid_frame",
                path,
                format!("Unknown frame '{}'.", s),
                "Use \"window\", \"none\", or an object such as {\"padding\": 0.08, \"radius\": 18}.",
            ));
            return None;
        }
        FrameSpec::Window(w) => w,
    };
    match w.style.as_deref() {
        None | Some("window") => {}
        Some("none") => return None,
        Some(other) => {
            issues.push(Issue::new(
                "invalid_frame",
                format!("{}.style", path),
                format!("Unknown frame style '{}'.", other),
                "Use window or none.",
            ));
            return None;
        }
    }
    let before = issues.len();
    let mut check = |ok: bool, field: &str, hint: &str| {
        if !ok {
            issues.push(Issue::new(
                "invalid_frame",
                format!("{}.{}", path, field),
                format!("Invalid {}.", field),
                hint,
            ));
        }
    };
    let padding = w.padding.unwrap_or(0.08);
    check(
        (0.0..=0.3).contains(&padding),
        "padding",
        "A fraction of the frame's shorter side, 0 to 0.3; 0.08 by default.",
    );
    let radius = w.radius.unwrap_or(18);
    check(
        radius <= 200,
        "radius",
        "Corner radius in pixels, 0 to 200; 18 by default.",
    );
    let shadow = w.shadow.unwrap_or(ShadowSpec {
        blur: None,
        opacity: None,
        offset: None,
    });
    let shadow_blur = shadow.blur.unwrap_or(60);
    check(
        shadow_blur <= 200,
        "shadow.blur",
        "Blur in pixels, 0 to 200; 60 by default.",
    );
    let shadow_opacity = shadow.opacity.unwrap_or(0.5);
    check(
        (0.0..=1.0).contains(&shadow_opacity),
        "shadow.opacity",
        "0 (no shadow) to 1; 0.5 by default.",
    );
    let [ox, oy] = shadow.offset.unwrap_or([0, 24]);
    check(
        ox.abs() <= 200 && oy.abs() <= 200,
        "shadow.offset",
        "[x, y] in pixels, each -200 to 200; [0, 24] by default.",
    );
    let titlebar = match w.titlebar.as_deref() {
        None => None,
        Some("macos") => Some(Titlebar::Macos),
        Some("plain") => Some(Titlebar::Plain),
        Some(_) => {
            check(false, "titlebar", "Use macos or plain.");
            None
        }
    };
    let border = w
        .border
        .and_then(|b| ass_color(&b, &format!("{}.border", path), issues));
    (issues.len() == before).then_some(Frame {
        padding,
        radius,
        shadow_blur,
        shadow_opacity,
        shadow_offset: (ox, oy),
        border,
        titlebar,
    })
}

fn resolve_backdrop(fill: FillSpec, base_dir: &Path, issues: &mut Vec<Issue>) -> Option<Backdrop> {
    let colors = |list: Vec<String>, field: &str, issues: &mut Vec<Issue>| {
        let path = format!("background.{}", field);
        if !(2..=8).contains(&list.len()) {
            issues.push(Issue::new(
                "invalid_background",
                &path,
                format!("{} color(s) given.", list.len()),
                "Give 2 to 8 colors, e.g. [\"#1e1b2e\", \"#3b1f4a\"].",
            ));
        }
        let parsed: Vec<_> = list
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let path = format!("{}[{}]", path, i);
                let color = ass_color(c, &path, issues)?;
                if color.alpha != 0 {
                    issues.push(Issue::new(
                        "invalid_color",
                        path,
                        format!("'{}' is transparent; a background is opaque.", c),
                        "Drop the @alpha suffix.",
                    ));
                    return None;
                }
                Some(color)
            })
            .collect();
        (parsed.len() == list.len() && (2..=8).contains(&list.len())).then_some(parsed)
    };
    let angle = fill.angle.unwrap_or(135.0);
    let backdrop = match (fill.gradient, fill.aurora, fill.image) {
        (Some(g), None, None) => {
            colors(g, "gradient", issues).map(|colors| Backdrop::Gradient { colors, angle })
        }
        (None, Some(a), None) => colors(a, "aurora", issues).map(Backdrop::Aurora),
        (None, None, Some(image)) => {
            let file = base_dir.join(image);
            if file.is_file() {
                Some(Backdrop::Image(file))
            } else {
                issues.push(Issue::new(
                    "source_not_found",
                    "background.image",
                    format!("File not found: {}", file.display()),
                    "Paths are relative to the timeline file's folder.",
                ));
                None
            }
        }
        _ => {
            issues.push(Issue::new(
                "invalid_background",
                "background",
                "A background object needs exactly one of gradient, aurora, or image.",
                "E.g. {\"gradient\": [\"#1e1b2e\", \"#3b1f4a\"], \"angle\": 135}.",
            ));
            None
        }
    };
    if fill.angle.is_some() && matches!(backdrop, Some(Backdrop::Aurora(_) | Backdrop::Image(_))) {
        issues.push(Issue::new(
            "invalid_background",
            "background.angle",
            "`angle` only applies to a gradient.",
            "Remove it, or use gradient.",
        ));
        return None;
    }
    backdrop
}

/// Taste problems in a valid timeline: it renders, but reads badly. `--check`
/// reports them as `warnings` so the agent can fix them too.
pub fn warnings(t: &Timeline) -> Vec<Issue> {
    let mut found = Vec::new();
    if matches!(t.clips[0].input, ClipInput::Color { .. })
        && !t
            .texts
            .iter()
            .any(|x| x.start.is_zero() && x.animate == Animate::None)
    {
        found.push(Issue::new(
            "empty_first_frame",
            "clips[0]",
            "The video opens on an empty card; feeds such as X use the first frame as the thumbnail.",
            "Open on the result or the product, or start a text at 0s with \"animate\": \"none\".",
        ));
    }
    let vertical = t.height > t.width;
    for (i, text) in t.texts.iter().enumerate() {
        let path = format!("text[{}]", i);
        let words = text.text.split_whitespace().count() as f64;
        let needed = Duration::from_secs_f64(READ_BASE + READ_PER_WORD * words);
        if text.length < needed {
            found.push(Issue::new(
                "text_too_short",
                &path,
                format!(
                    "\"{}\" is on screen {}ms; reading it takes about {}ms.",
                    text.text,
                    text.length.as_millis(),
                    needed.as_millis()
                ),
                "Keep a text 1.2s plus 0.3s per word, or cut words.",
            ));
        }
        let align = text.align.unwrap_or(text.preset.align());
        if vertical && align <= 3 && text.preset.margin_y() < FEED_UI_HEIGHT {
            found.push(Issue::new(
                "text_under_feed_ui",
                &path,
                "In a vertical video the bottom of the frame sits under the app's buttons and captions.",
                "Use position \"center\" or \"top\".",
            ));
        }
        let ([x0, y0, x1, y1], measured) = crate::compose::text_box(text, t);
        let (w, h) = (t.width as f64, t.height as f64);
        if y0 < SAFE_MARGIN * h
            || y1 > (1.0 - SAFE_MARGIN) * h
            || (measured && (x0 < SAFE_MARGIN * w || x1 > (1.0 - SAFE_MARGIN) * w))
        {
            found.push(Issue::new(
                "outside_safe_zone",
                &path,
                "Part of the text is outside the central 90% of the frame, which feeds and TVs may crop.",
                "Move it in with `position` or `offset`, or make it smaller.",
            ));
        }
        let end = text.start + text.length;
        let on_bar = t.bars.iter().any(|b| {
            let bh = b.height as f64;
            let (top, bottom) = match b.position {
                BarPosition::Top => (0.0, bh),
                BarPosition::Center => ((h - bh) / 2.0, (h + bh) / 2.0),
                BarPosition::Bottom => (h - bh, h),
            };
            b.start < end && text.start < b.start + b.length && y0 < bottom && top < y1
        });
        if text.bar.is_none() && on_bar {
            found.push(Issue::new(
                "text_on_bar",
                &path,
                "The text runs into a bar shown at the same time.",
                "Move it with `position` or `offset`, or set position bar-top or bar-bottom to put it in the bar.",
            ));
        }
        if let Some(j) = t.texts[..i].iter().position(|o| {
            o.align.unwrap_or(o.preset.align()) == align
                && o.preset.margin_y() == text.preset.margin_y()
                && o.start < end
                && text.start < o.start + o.length
        }) {
            found.push(Issue::new(
                "text_overlap",
                &path,
                format!("Shown in the same spot as text[{}] at the same time.", j),
                "Move one with `position`, or make their times not overlap.",
            ));
        }
    }
    found
}

fn resolve_clip(
    clip: ClipSpec,
    index: usize,
    path: &str,
    base_dir: &Path,
    probe: &dyn Fn(&Path) -> Result<MediaInfo, String>,
    issues: &mut Vec<Issue>,
    first_video_size: &mut Option<(u32, u32)>,
) -> Option<Clip> {
    let before = issues.len();
    let from =
        time(clip.from.as_ref(), &format!("{}.from", path), issues).unwrap_or(Duration::ZERO);
    let to = time(clip.to.as_ref(), &format!("{}.to", path), issues);
    let length = time(clip.length.as_ref(), &format!("{}.length", path), issues);
    if to.is_some() && length.is_some() {
        issues.push(Issue::new(
            "conflicting_range",
            path,
            "A clip takes `to` or `length`, not both.",
            "Remove one of them.",
        ));
    }

    let (input, length) = match (&clip.source, &clip.color) {
        (Some(_), Some(_)) | (None, None) => {
            issues.push(Issue::new(
                "clip_kind",
                path,
                "A clip needs exactly one of `source` (a video or image file) or `color`.",
                "E.g. {\"source\": \"demo.mp4\", \"from\": \"5s\", \"to\": \"12s\"} or {\"color\": \"#0b0b0f\", \"length\": \"2s\"}.",
            ));
            return None;
        }
        (None, Some(c)) => {
            let color = color(c, &format!("{}.color", path), issues);
            let Some(length) = length.or(to.map(|t| t.saturating_sub(from))) else {
                issues.push(Issue::new(
                    "missing_length",
                    format!("{}.length", path),
                    "A color clip needs a `length`.",
                    "E.g. \"length\": \"2s\".",
                ));
                return None;
            };
            (ClipInput::Color { color }, length)
        }
        (Some(source), None) => {
            let file = base_dir.join(source);
            let is_image = file
                .extension()
                .map(|e| IMAGE_EXTENSIONS.contains(&e.to_string_lossy().to_lowercase().as_str()))
                .unwrap_or(false);
            if !file.is_file() {
                issues.push(Issue::new(
                    "source_not_found",
                    format!("{}.source", path),
                    format!("File not found: {}", file.display()),
                    "Paths are relative to the timeline file's folder.",
                ));
                return None;
            }
            if is_image {
                let Some(length) = length.or(to.map(|t| t.saturating_sub(from))) else {
                    issues.push(Issue::new(
                        "missing_length",
                        format!("{}.length", path),
                        "An image clip needs a `length`.",
                        "E.g. \"length\": \"3s\".",
                    ));
                    return None;
                };
                let size = probe(&file).ok().and_then(|info| info.size);
                (ClipInput::Image { path: file, size }, length)
            } else {
                let info = match probe(&file) {
                    Ok(info) => info,
                    Err(e) => {
                        issues.push(Issue::new(
                            "unreadable_source",
                            format!("{}.source", path),
                            e,
                            "Check that the file is a video ffmpeg can open.",
                        ));
                        return None;
                    }
                };
                if info.size.is_none() {
                    issues.push(Issue::new(
                        "no_video_stream",
                        format!("{}.source", path),
                        format!("{} has no video.", file.display()),
                        "Use it as an audio layer instead, or pick a video or image file.",
                    ));
                    return None;
                }
                if index == 0 || first_video_size.is_none() {
                    *first_video_size = first_video_size.or(info.size);
                }
                // Containers such as a MediaRecorder .webm report no length:
                // then the clip must give one, and the end is not checked.
                let source_length = info.duration.unwrap_or(Duration::MAX);
                let end = match (to, length) {
                    (Some(to), _) => to,
                    (None, Some(len)) => from.saturating_add(len),
                    (None, None) if info.duration.is_none() => {
                        issues.push(Issue::new(
                            "unknown_length",
                            format!("{}.to", path),
                            format!("{} does not report its length.", file.display()),
                            "Give the clip a `to` or `length`.",
                        ));
                        return None;
                    }
                    (None, None) => source_length,
                };
                if from >= source_length {
                    issues.push(Issue::new(
                        "range_outside_source",
                        format!("{}.from", path),
                        format!("`from` ({}ms) is past the end of the source ({}ms).", from.as_millis(), source_length.as_millis()),
                        "Pick a start inside the video. `vidcapture render --check` reports each source's length.",
                    ));
                    return None;
                }
                if end > source_length.saturating_add(Duration::from_millis(50)) {
                    issues.push(Issue::new(
                        "range_outside_source",
                        format!("{}.to", path),
                        format!(
                            "The clip ends at {}ms, past the end of the source ({}ms).",
                            end.as_millis(),
                            source_length.as_millis()
                        ),
                        "Shorten the clip or move it earlier.",
                    ));
                    return None;
                }
                (
                    ClipInput::Video {
                        path: file,
                        start: from,
                        has_audio: info.has_audio,
                        size: info.size,
                    },
                    end.saturating_sub(from),
                )
            }
        }
    };
    if length.is_zero() {
        issues.push(Issue::new(
            "empty_range",
            path,
            "The clip has zero length.",
            "`to` must be after `from`, or `length` positive.",
        ));
        return None;
    }

    let speed = resolve_speed(clip.speed, &input, length, path, issues);
    let length = if speed == [(0.0, 1.0)] {
        length
    } else {
        Duration::from_secs_f64(output_time(&speed, length.as_secs_f64()))
    };

    let fit = match clip.fit.as_deref().unwrap_or("contain") {
        "contain" => Fit::Contain,
        "cover" => Fit::Cover,
        other => {
            issues.push(Issue::new(
                "invalid_fit",
                format!("{}.fit", path),
                format!("Unknown fit '{}'.", other),
                "Use contain (letterbox) or cover (fill and crop).",
            ));
            Fit::Contain
        }
    };

    let mut zoom_fallback = false;
    let (auto_zoom, zoom) = match clip.zoom {
        None => (false, Vec::new()),
        Some(ZoomSpec::Auto(word)) if word == "auto" => (true, Vec::new()),
        Some(ZoomSpec::Options(o)) => {
            for (key, value) in &o {
                let ok = match key.as_str() {
                    "auto" => value == &serde_json::json!(true),
                    "fallback" => {
                        zoom_fallback = value == "center-of-change";
                        zoom_fallback
                    }
                    _ => false,
                };
                if !ok {
                    issues.push(Issue::new(
                        "invalid_zoom",
                        format!("{}.zoom.{}", path, key),
                        format!("zoom.{} = {} is not accepted.", key, value),
                        "A zoom object takes \"auto\": true and optionally \"fallback\": \"center-of-change\".",
                    ));
                }
            }
            if !o.contains_key("auto") {
                issues.push(Issue::new(
                    "invalid_zoom",
                    format!("{}.zoom.auto", path),
                    "A zoom object needs \"auto\": true.",
                    "Add \"auto\": true, or write zoom keyframes instead.",
                ));
            }
            (true, Vec::new())
        }
        Some(ZoomSpec::Auto(word)) => {
            issues.push(Issue::new(
                "invalid_zoom",
                format!("{}.zoom", path),
                format!("Unknown zoom '{}'.", word),
                "Use \"auto\" or a list of keyframes.",
            ));
            (false, Vec::new())
        }
        Some(ZoomSpec::Keys(keys)) => (
            false,
            resolve_zoom(keys, &format!("{}.zoom", path), length, issues),
        ),
    };

    let transition = clip.transition.and_then(|t| {
        let tpath = format!("{}.transition", path);
        if index == 0 {
            issues.push(Issue::new(
                "transition_on_first_clip",
                &tpath,
                "The first clip has nothing to transition from.",
                "Move the transition to the second clip.",
            ));
            return None;
        }
        let kind = TRANSITIONS.iter().copied().find(|k| *k == t.kind);
        if kind.is_none() {
            issues.push(Issue::new(
                "invalid_transition",
                format!("{}.type", tpath),
                format!("Unknown transition '{}'.", t.kind),
                format!("Use one of: {}.", TRANSITIONS.join(", ")),
            ));
        }
        let len = time(t.length.as_ref(), &format!("{}.length", tpath), issues)
            .unwrap_or(DEFAULT_TRANSITION);
        Some(Transition {
            kind: kind?,
            length: len,
        })
    });

    let volume = clip.volume.unwrap_or(1.0);
    if !(0.0..=4.0).contains(&volume) {
        issues.push(Issue::new(
            "invalid_volume",
            format!("{}.volume", path),
            format!("Volume {} is out of range.", volume),
            "Use 0 (silent) to 4; 1 is unchanged.",
        ));
    }

    let pointer = resolve_pointer(
        clip.cursor.as_deref(),
        clip.input_offset,
        &input,
        path,
        issues,
    );

    if issues.len() > before {
        return None;
    }
    Some(Clip {
        id: None,
        frame: None,
        input,
        length,
        fit,
        auto_zoom,
        zoom_fallback,
        zoom,
        transition,
        volume,
        speed,
        pointer,
    })
}

/// A clip's `speed`: one rate, or a ramp of `{at, rate}` in source seconds
/// from the clip's `from`, played at 1 before its first `at`.
fn resolve_speed(
    spec: Option<SpeedSpec>,
    input: &ClipInput,
    source_length: Duration,
    path: &str,
    issues: &mut Vec<Issue>,
) -> Vec<(f64, f64)> {
    let path = format!("{}.speed", path);
    let before = issues.len();
    let rate_ok = |rate: f64, at: &str, issues: &mut Vec<Issue>| {
        if !(MIN_SPEED..=MAX_SPEED).contains(&rate) {
            issues.push(Issue::new(
                "invalid_speed",
                at,
                format!("Speed {} is out of range.", rate),
                format!(
                    "Use {} to {}; 1 is unchanged, 3 skims through typing.",
                    MIN_SPEED, MAX_SPEED
                ),
            ));
        }
    };
    let mut speed = vec![(0.0, 1.0)];
    match spec {
        None => {}
        Some(SpeedSpec::One(rate)) => {
            rate_ok(rate, &path, issues);
            speed = vec![(0.0, rate)];
        }
        Some(SpeedSpec::Ramp(ramp)) => {
            if ramp.is_empty() {
                issues.push(Issue::new(
                    "invalid_speed_ramp",
                    &path,
                    "The speed ramp is empty.",
                    "E.g. [{\"at\": 0, \"rate\": 3}, {\"at\": 1.5, \"rate\": 1}], `at` in seconds of the source from `from`.",
                ));
            }
            for (j, step) in ramp.into_iter().enumerate() {
                let at_path = format!("{}[{}].at", path, j);
                rate_ok(step.rate, &format!("{}[{}].rate", path, j), issues);
                let Some(at) = time(Some(&step.at), &at_path, issues) else {
                    continue;
                };
                let at = at.as_secs_f64();
                let last = speed.last().expect("speed starts with one step").0;
                if (j > 0 && at <= last) || at >= source_length.as_secs_f64() {
                    issues.push(Issue::new(
                        "invalid_speed_ramp",
                        at_path,
                        format!("A speed change at {}s does not fit.", at),
                        "Each `at` comes after the one before and inside the clip, in seconds of the source from `from`.",
                    ));
                } else if at == 0.0 {
                    speed[0].1 = step.rate;
                } else {
                    speed.push((at, step.rate));
                }
            }
        }
    }
    if issues.len() > before {
        return vec![(0.0, 1.0)];
    }
    if speed.iter().any(|s| s.1 != 1.0) && !matches!(input, ClipInput::Video { .. }) {
        issues.push(Issue::new(
            "speed_needs_video",
            path,
            "Only a video clip has a speed.",
            "Remove `speed`, or change the `length` of this clip.",
        ));
        return vec![(0.0, 1.0)];
    }
    speed
}

/// Seconds of a clip's source (from its `from`) to seconds of the clip as
/// rendered, through its speed steps.
pub fn output_time(speed: &[(f64, f64)], source: f64) -> f64 {
    let mut out = 0.0;
    for (k, &(at, rate)) in speed.iter().enumerate() {
        let end = speed.get(k + 1).map_or(f64::INFINITY, |s| s.0);
        if source <= end {
            return out + (source - at) / rate;
        }
        out += (end - at) / rate;
    }
    out
}

/// The inverse of [`output_time`].
pub fn source_time(speed: &[(f64, f64)], output: f64) -> f64 {
    let mut out = 0.0;
    for (k, &(at, rate)) in speed.iter().enumerate() {
        let end = speed.get(k + 1).map_or(f64::INFINITY, |s| s.0);
        let next = out + (end - at) / rate;
        if output <= next {
            return at + (output - out) * rate;
        }
        out = next;
    }
    output
}

/// Read the input log beside a video source, and the clip's `cursor` and
/// `input_offset` for it.
fn resolve_pointer(
    cursor: Option<&str>,
    input_offset: Option<f64>,
    input: &ClipInput,
    path: &str,
    issues: &mut Vec<Issue>,
) -> Option<Pointer> {
    let wants = cursor.is_some() || input_offset.is_some();
    let cursor = match cursor {
        None | Some("show") => Cursor::Show,
        Some("hide-idle") => Cursor::HideIdle,
        Some("none") => Cursor::None,
        Some(other) => {
            issues.push(Issue::new(
                "invalid_cursor",
                format!("{}.cursor", path),
                format!("Unknown cursor '{}'.", other),
                "Use show (default), hide-idle (hidden while it rests), or none.",
            ));
            Cursor::Show
        }
    };
    let offset = input_offset.unwrap_or(0.0);
    if !(-2.0..=2.0).contains(&offset) {
        issues.push(Issue::new(
            "invalid_input_offset",
            format!("{}.input_offset", path),
            format!("input_offset {} is out of range.", offset),
            "Seconds from -2 to 2; -0.2 draws the cursor and clicks 0.2s earlier.",
        ));
    }
    let log_path = match input {
        ClipInput::Video { path: video, .. } => {
            Some(input_log::sidecar_path(video)).filter(|p| p.is_file())
        }
        _ => None,
    };
    let Some(log_path) = log_path else {
        if wants {
            issues.push(Issue::new(
                "no_input_log",
                format!("{}.cursor", path),
                "cursor and input_offset need the input log beside the video source.",
                "Record with `vidcapture start --log-input`, which writes <name>.input.json next to <name>.mp4.",
            ));
        }
        return None;
    };
    let log = std::fs::read_to_string(&log_path)
        .map_err(|e| e.to_string())
        .and_then(|json| serde_json::from_str::<InputLog>(&json).map_err(|e| e.to_string()));
    match log {
        Ok(log) => Some(Pointer {
            log,
            cursor,
            offset,
            ass: None,
        }),
        // Only a clip that asked for the log fails on it; others render as before.
        Err(e) if !wants => {
            crate::terminal::print_warning(&format!(
                "{}: ignoring {}, which is not a readable input log: {}",
                path,
                log_path.display(),
                e
            ));
            None
        }
        Err(e) => {
            issues.push(Issue::new(
                "invalid_input_log",
                format!("{}.source", path),
                format!("Cannot read {}: {}", log_path.display(), e),
                "Record it again with `vidcapture start --log-input`, or delete it to render without it.",
            ));
            None
        }
    }
}

fn resolve_zoom(
    keys: Vec<ZoomKeySpec>,
    path: &str,
    clip_length: Duration,
    issues: &mut Vec<Issue>,
) -> Vec<ZoomKey> {
    let mut out: Vec<ZoomKey> = Vec::new();
    for (i, k) in keys.into_iter().enumerate() {
        let kpath = format!("{}[{}]", path, i);
        let Some(at) = time(Some(&k.at), &format!("{}.at", kpath), issues) else {
            continue;
        };
        let over =
            time(k.over.as_ref(), &format!("{}.over", kpath), issues).unwrap_or(DEFAULT_ZOOM_OVER);
        let scale = k
            .scale
            .unwrap_or_else(|| out.last().map_or(1.0, |p| p.scale));
        if !(1.0..=MAX_ZOOM).contains(&scale) {
            issues.push(Issue::new(
                "invalid_scale",
                format!("{}.scale", kpath),
                format!("Zoom scale {} is out of range.", scale),
                format!("Use 1 (no zoom) to {}; 2 shows half the frame.", MAX_ZOOM),
            ));
            continue;
        }
        if let Some([x, y]) = k.center
            && !((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y))
        {
            issues.push(Issue::new(
                "invalid_center",
                format!("{}.center", kpath),
                "center must be [x, y] fractions of the frame.",
                "E.g. [0.5, 0.5] is the middle, [0.8, 0.2] the top right.",
            ));
            continue;
        }
        let ease = k
            .ease
            .as_deref()
            .map(|e| {
                lookup(
                    EASES,
                    e,
                    &format!("{}.ease", kpath),
                    "invalid_ease",
                    "ease",
                    issues,
                )
            })
            .unwrap_or(Some(Ease::Smooth));
        let Some(ease) = ease else { continue };
        if let Some(prev) = out.last()
            && at < prev.at + prev.over
        {
            issues.push(Issue::new(
                "overlapping_zoom",
                format!("{}.at", kpath),
                format!("This move starts at {}ms, before the previous one finishes at {}ms.", at.as_millis(), (prev.at + prev.over).as_millis()),
                "Keyframes are measured from the clip start, in order, and each move must finish before the next starts.",
            ));
            continue;
        }
        if at >= clip_length {
            issues.push(Issue::new(
                "zoom_outside_clip",
                format!("{}.at", kpath),
                format!(
                    "The move starts at {}ms, after the clip ends ({}ms).",
                    at.as_millis(),
                    clip_length.as_millis()
                ),
                "Zoom times are measured from the start of the clip, not the timeline.",
            ));
            continue;
        }
        out.push(ZoomKey {
            at,
            over,
            scale,
            center: k.center.map(|[x, y]| (x, y)),
            ease,
        });
    }
    out
}

fn resolve_text(t: TextSpec, path: &str, clock: &Clock, issues: &mut Vec<Issue>) -> Option<Text> {
    let before = issues.len();
    if t.text.trim().is_empty() {
        issues.push(Issue::new(
            "empty_text",
            format!("{}.text", path),
            "Text is empty.",
            "Give it something to say.",
        ));
    }
    let w = window(path, t.from, t.to, t.length, clock, issues);
    let preset = lookup(
        PRESETS,
        t.preset.as_deref().unwrap_or("title"),
        &format!("{}.preset", path),
        "invalid_preset",
        "preset",
        issues,
    );
    let animate = lookup(
        ANIMATIONS,
        t.animate.as_deref().unwrap_or("fade"),
        &format!("{}.animate", path),
        "invalid_animate",
        "animation",
        issues,
    );
    let bar = match t.position.as_deref() {
        Some("bar-top") => Some(BarPosition::Top),
        Some("bar-bottom") => Some(BarPosition::Bottom),
        _ => None,
    };
    let align = t
        .position
        .as_deref()
        .filter(|_| bar.is_none())
        .and_then(|p| {
            lookup(
                POSITIONS,
                p,
                &format!("{}.position", path),
                "invalid_position",
                "position",
                issues,
            )
        })
        .or(bar.map(|_| 5));
    let color = t
        .color
        .as_deref()
        .and_then(|c| ass_color(c, &format!("{}.color", path), issues));
    let accent = t
        .accent
        .as_deref()
        .and_then(|c| ass_color(c, &format!("{}.accent", path), issues));
    if t.size == Some(0) {
        issues.push(Issue::new(
            "invalid_size",
            format!("{}.size", path),
            "size must be positive.",
            "Font size in pixels of the output, e.g. 96.",
        ));
    }
    let bad = |issues: &mut Vec<Issue>, ok: bool, field: &str, message: String, hint: &str| {
        if !ok {
            issues.push(Issue::new(
                "invalid_text_style",
                format!("{}.{}", path, field),
                message,
                hint,
            ));
        }
    };
    if let Some(f) = &t.font {
        bad(
            issues,
            !f.trim().is_empty() && !f.contains([',', '{', '}', '\\']),
            "font",
            format!("Invalid font '{}'.", f),
            "One font family name, e.g. \"Inter\"; load a font file with the timeline's `fonts`.",
        );
    }
    let ls = t.letter_spacing;
    bad(
        issues,
        ls.is_none_or(|v| (-0.2..=1.0).contains(&v)),
        "letter_spacing",
        format!("letter_spacing {} is out of range.", ls.unwrap_or(0.0)),
        "A fraction of the font size, -0.2 to 1; 0.1 spreads letters a little.",
    );
    let lh = t.line_height;
    bad(
        issues,
        lh.is_none_or(|v| (0.5..=3.0).contains(&v)),
        "line_height",
        format!("line_height {} is out of range.", lh.unwrap_or(0.0)),
        "A multiple of the font size, 0.5 to 3; about 1.2 is normal.",
    );
    let lines = t.text.lines().count();
    if let Some(p) = preset.filter(|p| matches!(p, Preset::Split | Preset::Stat)) {
        bad(
            issues,
            lines == 2,
            "text",
            format!("A {:?} text has two lines; this one has {}.", p, lines).to_lowercase(),
            "Put a line break between them: \"MEET\\nKuroko\".",
        );
        bad(
            issues,
            lh.is_none() && t.size.is_none() && ls.is_none(),
            "preset",
            "line_height, size and letter_spacing do not apply to split and stat texts.".into(),
            "Remove them; each line takes its preset's size.",
        );
        bad(
            issues,
            t.marker.is_none() && !matches!(animate, Some(Animate::CharsUp | Animate::Ticker)),
            "preset",
            "marker, chars-up and ticker measure one size of text, and split and stat have two."
                .into(),
            "Use another preset, or another animation.",
        );
    }
    bad(
        issues,
        lh.is_none() || animate != Some(Animate::Counter),
        "line_height",
        "A counter cannot use line_height.".into(),
        "Remove line_height.",
    );
    let offset = t.offset.unwrap_or([0.0, 0.0]);
    bad(
        issues,
        offset.iter().all(|v| (-1.0..=1.0).contains(v)),
        "offset",
        "offset is out of range.".into(),
        "[x, y] as fractions of the frame, each -1 to 1; [0, 0.05] moves the text down 5%.",
    );
    let stroke = t.stroke.and_then(|st| {
        let width = st.width.unwrap_or(3.0);
        bad(
            issues,
            (0.0..=40.0).contains(&width),
            "stroke.width",
            format!("Stroke width {} is out of range.", width),
            "Pixels, 0 to 40.",
        );
        let color = ass_color(
            st.color.as_deref().unwrap_or("#000000"),
            &format!("{}.stroke.color", path),
            issues,
        )?;
        Some((color, width))
    });
    if stroke.is_some() && preset.is_some_and(style_is_boxed) {
        issues.push(Issue::new(
            "invalid_text_style",
            format!("{}.stroke", path),
            "This preset draws a box with the outline; a stroke would recolor the box.",
            "Use `accent` for the box color, or a preset without a box.",
        ));
    }
    let shadow = t.shadow.and_then(|sh| {
        let blur = sh.blur.unwrap_or(8.0);
        let offset = sh.offset.unwrap_or([0.0, 6.0]);
        if !(0.0..=60.0).contains(&blur) || offset.iter().any(|v| v.abs() > 200.0) {
            issues.push(Issue::new(
                "invalid_text_style",
                format!("{}.shadow", path),
                "Shadow blur or offset is out of range.",
                "blur 0 to 60 pixels, offset [x, y] each -200 to 200 pixels.",
            ));
        }
        let color = ass_color(
            sh.color.as_deref().unwrap_or("#000000@0.6"),
            &format!("{}.shadow.color", path),
            issues,
        )?;
        Some(TextShadow {
            color,
            blur,
            offset: (offset[0], offset[1]),
        })
    });
    let marker = t
        .marker
        .as_deref()
        .and_then(|c| ass_color(c, &format!("{}.marker", path), issues));
    let r = t.radius;
    bad(
        issues,
        r.is_none_or(|r| (0.0..=1000.0).contains(&r) && preset.is_none_or(style_is_boxed)),
        "radius",
        format!("radius {} does not apply here.", r.unwrap_or(0.0)),
        "Pixels, 0 to 1000, on a lower-third, caption or badge; 1000 makes a pill.",
    );
    let highlight = t
        .highlight
        .as_deref()
        .and_then(|c| ass_color(c, &format!("{}.highlight", path), issues));
    let weight = t.weight.as_deref().and_then(|v| {
        lookup(
            WEIGHTS,
            v,
            &format!("{}.weight", path),
            "invalid_weight",
            "weight",
            issues,
        )
    });
    let exit = lookup(
        EXITS,
        t.exit.as_deref().unwrap_or("fade"),
        &format!("{}.exit", path),
        "invalid_exit",
        "exit",
        issues,
    );
    bad(
        issues,
        animate != Some(Animate::Ticker) || matches!(exit, Some(Exit::Fade | Exit::None) | None),
        "exit",
        "A ticker leaves by crossing the frame; it can only fade out at the end.".into(),
        "Use exit \"fade\" (the default) or \"none\".",
    );
    let upper = match t.case.as_deref() {
        None => false,
        Some("upper") => true,
        Some(other) => {
            issues.push(Issue::new(
                "invalid_text_style",
                format!("{}.case", path),
                format!("Unknown case '{}'.", other),
                "Use upper.",
            ));
            false
        }
    };
    if animate == Some(Animate::Counter) && first_number(&t.text).is_none() {
        issues.push(Issue::new(
            "counter_needs_number",
            format!("{}.text", path),
            "A counter counts up to the first number in the text; this text has none.",
            "Write the number to reach, e.g. \"4 h\" or \"98%\".",
        ));
    }
    if issues.len() > before {
        return None;
    }
    let (start, length) = w?;
    Some(Text {
        text: if upper { t.text.to_uppercase() } else { t.text },
        start,
        length,
        preset: preset?,
        animate: animate?,
        align,
        color,
        accent,
        size: t.size,
        font: t.font,
        weight,
        letter_spacing: ls,
        line_height: lh,
        stroke,
        shadow,
        highlight,
        marker,
        radius: t.radius,
        bar,
        offset: (offset[0], offset[1]),
        exit: exit?,
    })
}

/// Presets that draw a box behind the text with the outline color.
fn style_is_boxed(p: Preset) -> bool {
    matches!(p, Preset::LowerThird | Preset::Caption | Preset::Badge)
}

/// The first number in `text`: where it starts, its length in characters,
/// its value, and how many decimals it is written with.
pub fn first_number(text: &str) -> Option<(usize, usize, f64, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let start = chars.iter().position(|c| c.is_ascii_digit())?;
    let mut end = start;
    while end < chars.len()
        && (chars[end].is_ascii_digit()
            || (chars[end] == '.' && chars.get(end + 1).is_some_and(|c| c.is_ascii_digit())))
    {
        end += 1;
    }
    let digits: String = chars[start..end].iter().collect();
    let decimals = digits.split_once('.').map_or(0, |(_, d)| d.len());
    Some((start, end - start, digits.parse().ok()?, decimals))
}

fn resolve_audio(
    a: AudioSpec,
    path: &str,
    base_dir: &Path,
    probe: &dyn Fn(&Path) -> Result<MediaInfo, String>,
    clock: &Clock,
    issues: &mut Vec<Issue>,
) -> Option<AudioLayer> {
    let before = issues.len();
    let duration = clock.duration;
    let at = clock
        .time(a.at.as_ref(), &format!("{}.at", path), issues)
        .unwrap_or(Duration::ZERO);
    let from = time(a.from.as_ref(), &format!("{}.from", path), issues).unwrap_or(Duration::ZERO);
    let to = time(a.to.as_ref(), &format!("{}.to", path), issues);
    let length = time(a.length.as_ref(), &format!("{}.length", path), issues);
    let fade_in =
        time(a.fade_in.as_ref(), &format!("{}.fade_in", path), issues).unwrap_or(Duration::ZERO);
    let fade_out =
        time(a.fade_out.as_ref(), &format!("{}.fade_out", path), issues).unwrap_or(Duration::ZERO);
    let volume = a.volume.unwrap_or(1.0);
    if !(0.0..=4.0).contains(&volume) {
        issues.push(Issue::new(
            "invalid_volume",
            format!("{}.volume", path),
            format!("Volume {} is out of range.", volume),
            "Use 0 (silent) to 4; 1 is unchanged.",
        ));
    }
    if at >= duration {
        issues.push(Issue::new(
            "outside_timeline",
            format!("{}.at", path),
            format!(
                "Starts at {}ms, after the video ends ({}ms).",
                at.as_millis(),
                duration.as_millis()
            ),
            "`at` is measured from the start of the rendered video.",
        ));
    }

    let (input, natural) = match (&a.source, &a.sfx) {
        (Some(_), Some(_)) | (None, None) => {
            issues.push(Issue::new(
                "audio_kind",
                path,
                "An audio layer needs exactly one of `source` (a music or sound file) or `sfx`.",
                format!(
                    "Built-in sounds: {}.",
                    SFX.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
                ),
            ));
            return None;
        }
        (None, Some(name)) => {
            let sfx = lookup(
                SFX,
                name,
                &format!("{}.sfx", path),
                "invalid_sfx",
                "sound effect",
                issues,
            )?;
            let natural = if to.is_none() && length.is_none() {
                sfx.natural_length()
            } else {
                None
            };
            (AudioInput::Sfx(sfx), natural)
        }
        (Some(source), None) => {
            let file = base_dir.join(source);
            if !file.is_file() {
                issues.push(Issue::new(
                    "source_not_found",
                    format!("{}.source", path),
                    format!("File not found: {}", file.display()),
                    "Paths are relative to the timeline file's folder.",
                ));
                return None;
            }
            let info = match probe(&file) {
                Ok(info) => info,
                Err(e) => {
                    issues.push(Issue::new(
                        "unreadable_source",
                        format!("{}.source", path),
                        e,
                        "Check that the file is audio ffmpeg can open.",
                    ));
                    return None;
                }
            };
            if !info.has_audio {
                issues.push(Issue::new(
                    "no_audio_stream",
                    format!("{}.source", path),
                    format!("{} has no audio.", file.display()),
                    "Pick a file with sound.",
                ));
                return None;
            }
            let natural = if a.looped {
                None
            } else {
                info.duration.map(|d| d.saturating_sub(from))
            };
            (
                AudioInput::File {
                    path: file,
                    start: from,
                    looped: a.looped,
                },
                natural,
            )
        }
    };

    let wanted = match (to, length) {
        (Some(_), Some(_)) => {
            issues.push(Issue::new(
                "conflicting_range",
                path,
                "An audio layer takes `to` or `length`, not both.",
                "Remove one of them.",
            ));
            return None;
        }
        (Some(to), None) => Some(to.saturating_sub(from)),
        (None, len) => len,
    };
    let room = duration.saturating_sub(at);
    let length = [wanted, natural, Some(room)]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(room);
    if length.is_zero() && issues.len() == before {
        issues.push(Issue::new(
            "empty_range",
            path,
            "The audio layer has zero length.",
            "Check `from`, `to`, and `length`.",
        ));
    }
    let first_beat = time(
        a.first_beat.as_ref(),
        &format!("{}.first_beat", path),
        issues,
    );
    let beats = match (&input, a.bpm, first_beat) {
        (_, Some(bpm), _) if !(40.0..=240.0).contains(&bpm) => {
            issues.push(Issue::new(
                "invalid_bpm",
                format!("{}.bpm", path),
                format!("bpm {} is out of range.", bpm),
                "40 to 240; `vidcapture beats music.mp3` measures a song's.",
            ));
            None
        }
        (AudioInput::Sfx(Sfx::Beat), bpm, None) => {
            Some((at.as_secs_f64(), 60.0 / bpm.unwrap_or(120.0)))
        }
        (AudioInput::File { start, .. }, Some(bpm), first) => Some((
            at.as_secs_f64() + first.unwrap_or_default().as_secs_f64() - start.as_secs_f64(),
            60.0 / bpm,
        )),
        (_, None, None) => None,
        _ => {
            issues.push(Issue::new(
                "invalid_bpm",
                path,
                "`bpm` goes on a music file or the `beat` sound, and `first_beat` on a music file with a `bpm`.",
                "`vidcapture beats music.mp3` prints both for a song.",
            ));
            None
        }
    };
    if issues.len() > before {
        return None;
    }
    Some(AudioLayer {
        input,
        at,
        length,
        volume,
        fade_in: fade_in.min(length),
        fade_out: fade_out.min(length),
        duck: a.duck,
        beats,
    })
}

/// Typewriter: the time between letters for `count` letters in `length`.
pub fn typing_step(length: Duration, count: usize) -> Duration {
    Duration::from_millis((length.as_millis() as u64 * 6 / 10 / count.max(1) as u64).clamp(1, 60))
}

/// The sound a text's or effect's `sfx` adds at `start`: a built-in sound,
/// or with `auto` the one that goes with its animation. Typing plays for
/// `typing`; the others for their own length, cut at the end of the video.
fn cue(
    name: &str,
    auto: Option<Sfx>,
    start: Duration,
    typing: Duration,
    path: &str,
    duration: Duration,
    issues: &mut Vec<Issue>,
) -> Option<AudioLayer> {
    let path = format!("{}.sfx", path);
    let sfx = if name == "auto" {
        let Some(sfx) = auto else {
            issues.push(Issue::new(
                "no_auto_sfx",
                path,
                "No sound goes with this animation or effect automatically.",
                "auto covers pop, typewriter, glitch and slide-* texts and glitch, zoom-punch and shake effects; name a sound instead, e.g. \"sfx\": \"whoosh\".",
            ));
            return None;
        };
        sfx
    } else {
        lookup(SFX, name, &path, "invalid_sfx", "sound effect", issues)?
    };
    let natural = if sfx == Sfx::Typing {
        Some(typing)
    } else {
        sfx.natural_length()
    };
    let room = duration.saturating_sub(start);
    Some(AudioLayer {
        input: AudioInput::Sfx(sfx),
        at: start,
        length: natural.map_or(room, |n| n.min(room)),
        volume: 1.0,
        fade_in: Duration::ZERO,
        fade_out: Duration::ZERO,
        duck: false,
        beats: (sfx == Sfx::Beat).then_some((start.as_secs_f64(), 0.5)),
    })
}

/// Resolve a `from` + `to`/`length` window on the timeline. With neither end,
/// the window runs to the end of the video.
fn window(
    path: &str,
    from: Option<TimeSpec>,
    to: Option<TimeSpec>,
    length: Option<TimeSpec>,
    clock: &Clock,
    issues: &mut Vec<Issue>,
) -> Option<(Duration, Duration)> {
    let duration = clock.duration;
    let start = clock
        .time(from.as_ref(), &format!("{}.from", path), issues)
        .unwrap_or(Duration::ZERO);
    let to = clock.time(to.as_ref(), &format!("{}.to", path), issues);
    let length = time(length.as_ref(), &format!("{}.length", path), issues);
    let end = match (to, length) {
        (Some(_), Some(_)) => {
            issues.push(Issue::new(
                "conflicting_range",
                path,
                "Use `to` or `length`, not both.",
                "Remove one of them.",
            ));
            return None;
        }
        (Some(to), None) => to,
        (None, Some(len)) => start + len,
        (None, None) => duration,
    };
    if start >= duration {
        issues.push(Issue::new(
            "outside_timeline",
            format!("{}.from", path),
            format!("Starts at {}ms, after the video ends ({}ms).", start.as_millis(), duration.as_millis()),
            "Times are measured from the start of the rendered video; check the total with --check.",
        ));
        return None;
    }
    if end <= start {
        issues.push(Issue::new(
            "empty_range",
            path,
            format!(
                "The window from {}ms to {}ms is empty.",
                start.as_millis(),
                end.as_millis()
            ),
            "`to` must be after `from`.",
        ));
        return None;
    }
    Some((start, end.min(duration) - start))
}

/// The rendered video's clock, for times that may refer to clips.
struct Clock<'a> {
    duration: Duration,
    /// Every clip's `id`, in order.
    ids: &'a [Option<String>],
    /// Every clip's start and end; `None` while any part of the timeline
    /// is broken, when the clock cannot be worked out.
    spans: Option<Vec<(Duration, Duration)>>,
}

impl Clock<'_> {
    /// A time on the rendered video: a plain time, or `"end"` or
    /// `"<clip id>.start"`/`".end"`, optionally followed by `+` or `-` and a time.
    fn time(
        &self,
        value: Option<&TimeSpec>,
        path: &str,
        issues: &mut Vec<Issue>,
    ) -> Option<Duration> {
        let Some(TimeSpec::Text(text)) = value else {
            return time(value, path, issues);
        };
        let text = text.trim();
        // The sign right after the anchor: a '-' inside an id (`my-clip.start`,
        // `end-card.start`) is not the offset's.
        let signs = || text.match_indices(['+', '-']).map(|(i, _)| i);
        let split = signs()
            .find(|&i| {
                text[..i].trim_end().ends_with(".start") || text[..i].trim_end().ends_with(".end")
            })
            .or_else(|| signs().find(|&i| text[..i].trim_end() == "end"));
        let (base, offset) = split.map_or((text, ""), |i| text.split_at(i));
        let anchor = match base.trim_end().rsplit_once('.') {
            // Unknown while the timeline is broken; that error is reported.
            None if base.trim_end() == "end" => self.spans.as_ref().map(|_| self.duration),
            Some((id, edge @ ("start" | "end"))) => {
                let Some(k) = self.ids.iter().position(|x| x.as_deref() == Some(id)) else {
                    let known: Vec<&str> = self.ids.iter().flatten().map(String::as_str).collect();
                    issues.push(Issue::new(
                        "unknown_clip_id",
                        path,
                        format!("No clip has the id '{}'.", id),
                        if known.is_empty() {
                            "Add \"id\" to the clip this time refers to.".to_string()
                        } else {
                            format!("Clip ids: {}.", known.join(", "))
                        },
                    ));
                    return None;
                };
                let (start, end) = self.spans.as_ref()?[k];
                Some(if edge == "start" { start } else { end })
            }
            _ => None,
        };
        let Some(anchor) = anchor else {
            return if base.trim_end() == "end" {
                None
            } else {
                time(value, path, issues)
            };
        };
        if offset.is_empty() {
            return Some(anchor);
        }
        let (sign, rest) = offset.split_at(1);
        let rest = rest.trim();
        let delta = rest
            .parse()
            .map_or_else(|_| TimeSpec::Text(rest.to_string()), TimeSpec::Seconds);
        let delta = time(Some(&delta), path, issues)?;
        let at = if sign == "+" {
            Some(anchor + delta)
        } else {
            anchor.checked_sub(delta)
        };
        if at.is_none() {
            issues.push(Issue::new(
                "invalid_time",
                path,
                format!("'{}' is before the start of the video.", text),
                "Subtract less, or refer to a later clip.",
            ));
        }
        at
    }
}

fn time(value: Option<&TimeSpec>, path: &str, issues: &mut Vec<Issue>) -> Option<Duration> {
    let parsed = match value? {
        TimeSpec::Seconds(s) if *s >= 0.0 && s.is_finite() => {
            Ok(Duration::from_millis((s * 1000.0).round() as u64))
        }
        TimeSpec::Seconds(s) => Err(format!("Negative time: {}", s)),
        TimeSpec::Text(t) => parse_timespec(t.trim()),
    }
    .and_then(|d| {
        // Bounded so sums of times can never overflow.
        if d > MAX_TIME {
            Err(format!("Time {}ms is longer than a day.", d.as_millis()))
        } else {
            Ok(d)
        }
    });
    parsed
        .map_err(|e| {
            issues.push(Issue::new(
                "invalid_time",
                path,
                e,
                "Use seconds (2.5) or a timespec: \"2.5s\", \"1500ms\", \"1m30s\", \"00:01:30.5\".",
            ))
        })
        .ok()
}

fn lookup<T: Copy>(
    table: &[(&str, T)],
    name: &str,
    path: &str,
    code: &'static str,
    what: &str,
    issues: &mut Vec<Issue>,
) -> Option<T> {
    let found = table.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
    if found.is_none() {
        issues.push(Issue::new(
            code,
            path,
            format!("Unknown {} '{}'.", what, name),
            format!(
                "Use one of: {}.",
                table.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
            ),
        ));
    }
    found
}

fn color(value: &str, path: &str, issues: &mut Vec<Issue>) -> String {
    parse_ffmpeg_color(value, path)
        .map_err(|e| {
            issues.push(Issue::new(
                "invalid_color",
                path,
                e,
                "Use #RRGGBB, optionally with an alpha suffix: \"#D97757\", \"#000000@0.6\".",
            ))
        })
        .unwrap_or_default()
}

/// Convert `#RRGGBB[@alpha]`, `white`, or `black` into an ASS color.
fn ass_color(value: &str, path: &str, issues: &mut Vec<Issue>) -> Option<AssColor> {
    let parsed = parse_ass_color(value);
    if parsed.is_none() {
        issues.push(Issue::new("invalid_color", path, format!("Invalid color '{}'.", value), "Text, gradient and border colors are #RRGGBB, optionally with an alpha suffix (\"#FFFFFF@0.8\"), or white/black."));
    }
    parsed
}

pub fn parse_ass_color(value: &str) -> Option<AssColor> {
    let (rgb, alpha) = match value.split_once('@') {
        Some((rgb, a)) => (
            rgb,
            a.parse::<f64>().ok().filter(|a| (0.0..=1.0).contains(a))?,
        ),
        None => (value, 1.0),
    };
    let hex = match rgb.to_lowercase().as_str() {
        "white" => "ffffff".to_string(),
        "black" => "000000".to_string(),
        other => other.strip_prefix('#')?.to_string(),
    };
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some(AssColor {
        r: byte(0)?,
        g: byte(2)?,
        b: byte(4)?,
        alpha: ((1.0 - alpha) * 255.0).round() as u8,
    })
}

pub fn parse_size(size: &str) -> Option<(u32, u32)> {
    let (w, h) = size.split_once('x')?;
    let (w, h): (u32, u32) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    (w >= 16 && h >= 16 && w <= 7680 && h <= 7680 && w % 2 == 0 && h % 2 == 0).then_some((w, h))
}

/// Every field the timeline accepts, as a JSON Schema, for agents.
pub const SCHEMA: &str = include_str!("timeline.schema.json");

#[cfg(test)]
mod tests {
    use super::*;

    fn no_probe(_: &Path) -> Result<MediaInfo, String> {
        Err("no media in this test".into())
    }

    fn resolve_str(json: &str) -> Result<Timeline, Vec<Issue>> {
        resolve(parse(json).map_err(|i| vec![i])?, Path::new("."), &no_probe)
    }

    #[test]
    fn texts_and_effects_cue_their_sound() {
        let t = resolve_str(
            r##"{"clips":[{"color":"#000000","length":4}],
            "text":[{"text":"abcd","from":1,"length":2,"animate":"typewriter","sfx":"auto"},
                    {"text":"x","from":0.5,"length":1,"sfx":"boom"}],
            "effects":[{"type":"zoom-punch","from":3.5,"length":0.3,"sfx":"auto"}],
            "audio":[{"sfx":"beat","bpm":96}]}"##,
        )
        .unwrap();
        let sounds: Vec<_> = t
            .audio
            .iter()
            .map(|a| (a.input.clone(), a.at.as_millis(), a.length.as_millis()))
            .collect();
        assert_eq!(
            sounds,
            vec![
                (AudioInput::Sfx(Sfx::Beat), 0, 4000),
                // 4 letters 60ms apart.
                (AudioInput::Sfx(Sfx::Typing), 1000, 240),
                (AudioInput::Sfx(Sfx::Boom), 500, 1800),
                // Cut at the end of the video.
                (AudioInput::Sfx(Sfx::Hit), 3500, 500),
            ]
        );
        assert_eq!(t.audio[0].beats, Some((0.0, 0.625)));
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":4}],
                "text":[{"text":"a","animate":"fade","sfx":"auto"},{"text":"b","sfx":"bang"}],
                "audio":[{"sfx":"hit","bpm":120},{"sfx":"beat","bpm":300}]}"##
            ),
            vec!["no_auto_sfx", "invalid_sfx", "invalid_bpm", "invalid_bpm"]
        );
    }

    #[test]
    fn snapping_keeps_short_items_beds_and_cues_whole() {
        // 120 bpm. Cut a moves 2.05s -> 2s, cut b 3.4s -> 3.5s: the video
        // grows from 4.45s to 4.5s.
        let t = resolve_str(r##"{"snap_to_beats":true,
            "clips":[{"id":"a","color":"#000000","length":2.05},{"color":"#ffffff","length":1.4},{"color":"#000000","length":1}],
            "text":[{"text":"x","from":"a.end-0.03","to":"a.end"},
                    {"text":"y","from":1.4,"length":0.05,"sfx":"pop"}],
            "audio":[{"sfx":"beat"}]}"##)
        .unwrap();
        assert_eq!(t.duration().as_millis(), 4500);
        // Moved with the cut instead of squeezed to nothing.
        let x = &t.texts[0];
        assert_eq!((x.start.as_millis(), x.length.as_millis()), (1970, 30));
        // The bed still plays to the end.
        assert_eq!(t.audio[0].length.as_millis(), 4500);
        // The beat at 1.5s is past the text's end: neither it nor its pop move.
        assert_eq!(t.texts[1].start.as_millis(), 1400);
        assert_eq!(t.audio[1].at.as_millis(), 1400);
    }

    #[test]
    fn snap_to_beats_moves_cuts_and_starts_onto_the_beat() {
        // 120 bpm: a beat every 0.5s.
        let t = resolve_str(r##"{"snap_to_beats":true,
            "clips":[{"id":"a","color":"#000000","length":1.9},{"color":"#ffffff","length":2}],
            "text":[{"text":"hi","from":"a.end+0.12","to":"end"},{"text":"far","from":0.25,"length":1}],
            "effects":[{"type":"flash","from":0.6,"length":0.3}],
            "audio":[{"sfx":"beat"},{"sfx":"hit","at":1.05},{"sfx":"riser","at":0.3,"length":0.6}]}"##)
        .unwrap();
        let moves: Vec<_> = t
            .snapped
            .iter()
            .map(|(p, a, b)| (p.as_str(), a.as_millis(), b.as_millis()))
            .collect();
        assert_eq!(
            moves,
            vec![
                // A color card grows to the beat; what follows moves with it.
                ("clips[0].end", 1900, 2000),
                ("text[0].from", 2120, 2000),
                ("effects[0].from", 600, 500),
                ("audio[1].at", 1050, 1000),
                // A riser's end lands on the beat at 1s.
                ("audio[2].at", 300, 400),
            ]
        );
        assert_eq!(t.clips[0].length, Duration::from_secs(2));
        // Half a beat from either beat, so it stays where it was.
        assert_eq!(
            (t.texts[1].start.as_millis(), t.texts[1].length.as_millis()),
            (250, 1000)
        );
        assert_eq!(t.texts[0].length, Duration::from_secs(2));
        assert_eq!(t.effects[0].length.as_millis(), 400);
        assert_eq!(
            codes(r##"{"snap_to_beats":true,"clips":[{"color":"#000000","length":1}]}"##),
            vec!["no_beat_grid"]
        );
    }

    fn codes(json: &str) -> Vec<&'static str> {
        resolve_str(json)
            .unwrap_err()
            .into_iter()
            .map(|i| i.code)
            .collect()
    }

    #[test]
    fn color_clips_add_up_less_transition_overlap() {
        let t = resolve_str(
            r##"{"clips":[{"color":"#000000","length":"2s"},
                         {"color":"#ffffff","length":3,"transition":{"type":"fade","length":"500ms"}}]}"##,
        )
        .unwrap();
        assert_eq!(t.duration(), Duration::from_millis(4500));
        assert_eq!((t.width, t.height, t.fps), (1920, 1080, 30));
    }

    #[test]
    fn times_can_refer_to_clips_which_meet_in_the_middle_of_a_transition() {
        let t = resolve_str(
            r##"{"clips": [
                {"id": "intro", "color": "#000000", "length": "2s"},
                {"id": "my-chat", "color": "#111111", "length": "3s",
                 "transition": {"type": "fade", "length": "1s"}}],
             "text": [{"text": "Hi", "from": "intro.end", "to": "end-0.5"},
                      {"text": "Yo", "from": "my-chat.start-250ms", "to": "my-chat.end"}],
             "audio": [{"sfx": "whoosh", "at": "my-chat.start+0.3"}]}"##,
        )
        .unwrap();
        let ms = |d: Duration| d.as_millis();
        let spans: Vec<_> = t
            .spans()
            .iter()
            .map(|s| (ms(s.0), ms(s.1), ms(s.2), ms(s.3)))
            .collect();
        assert_eq!(spans, [(0, 1500, 0, 2000), (1500, 4000, 1000, 4000)]);
        assert_eq!((ms(t.texts[0].start), ms(t.texts[0].length)), (1500, 2000));
        assert_eq!((ms(t.texts[1].start), ms(t.texts[1].length)), (1250, 2750));
        assert_eq!(ms(t.audio[0].at), 1800);

        assert_eq!(
            codes(
                r##"{"clips": [{"id": "a", "color": "#000000", "length": "2s"},
                               {"id": "a", "color": "#000000", "length": "2s"},
                               {"id": "end", "color": "#000000", "length": "2s"}],
                     "text": [{"text": "x", "from": "b.start"}]}"##
            ),
            ["duplicate_clip_id", "invalid_clip_id", "unknown_clip_id"]
        );
        assert_eq!(
            codes(
                r##"{"clips": [{"id": "a", "color": "#000000", "length": "2s"}],
                     "text": [{"text": "x", "from": "b.start"}, {"text": "y", "from": "a.start-1s"}]}"##
            ),
            ["unknown_clip_id", "invalid_time"]
        );
        // A broken timeline still names a bad id, and "end" does not overflow.
        assert_eq!(
            codes(
                r##"{"font": "a,b", "clips": [{"id": "end-card", "color": "#000000", "length": "2s"}],
                     "text": [{"text": "x", "from": "chta.start"}, {"text": "y", "from": "end+0.5", "length": 1},
                              {"text": "z", "from": "end", "length": 1}]}"##
            ),
            ["invalid_font", "unknown_clip_id"]
        );
        let t = resolve_str(
            r##"{"clips": [{"id": "end-card", "color": "#000000", "length": "2s"}],
                 "text": [{"text": "x", "from": "end-card.start + 0.5", "to": "end - 0.5s"}]}"##,
        )
        .unwrap();
        assert_eq!((ms(t.texts[0].start), ms(t.texts[0].length)), (500, 1000));
    }

    #[test]
    fn frames_apply_to_footage_only_and_validate_every_field() {
        let t = resolve_str(
            r##"{"frame": "window", "background": {"gradient": ["#000000", "#ffffff"]},
                 "clips": [{"color": "#000000", "length": 1}]}"##,
        )
        .unwrap();
        assert_eq!(t.clips[0].frame, None);
        assert!(matches!(t.backdrop, Some(Backdrop::Gradient { angle, .. }) if angle == 135.0));
        let none = r##"{"frame": {"radius": 0}, "clips": [{"color": "#000000", "length": 1, "frame": "none"}]}"##;
        assert!(resolve_str(none).is_ok());

        assert_eq!(
            codes(
                r##"{"frame": {"padding": 0.5, "radius": 300, "titlebar": "win",
                               "shadow": {"opacity": 2}, "border": "red"},
                     "clips": [{"color": "#000000", "length": 1, "frame": "box"}]}"##
            ),
            [
                "invalid_frame",
                "invalid_frame",
                "invalid_frame",
                "invalid_frame",
                "invalid_color",
                "invalid_frame"
            ]
        );
        assert_eq!(
            codes(
                r##"{"background": {"gradient": ["#000000"]}, "clips": [{"color": "#000000", "length": 1}]}"##
            ),
            ["invalid_background"]
        );
        assert_eq!(
            codes(
                r##"{"background": {"aurora": ["#000000", "#ffffff"], "angle": 90}, "clips": [{"color": "#000000", "length": 1}]}"##
            ),
            ["invalid_background"]
        );
        assert_eq!(
            codes(
                r##"{"background": {"image": "nope.png", "aurora": ["#000000", "#ffffff"]}, "clips": [{"color": "#000000", "length": 1}]}"##
            ),
            ["invalid_background"]
        );
    }

    #[test]
    fn text_styles_are_validated_and_case_applies_before_rendering() {
        let t = resolve_str(
            r##"{"clips": [{"color": "#000000", "length": 3}],
                 "text": [{"text": "meet **x**", "case": "upper", "weight": "black", "highlight": "#ff0000"}]}"##,
        )
        .unwrap();
        assert_eq!(
            (t.texts[0].text.as_str(), t.texts[0].weight),
            ("MEET **X**", Some(900))
        );
        assert_eq!(
            codes(
                r##"{"clips": [{"color": "#000000", "length": 3}], "fonts": ["nope.ttf"],
                     "text": [{"text": "a", "font": "A,B", "weight": "heavy", "case": "title", "letter_spacing": 2,
                               "offset": [0, 3], "exit": "spin", "stroke": {"width": 50}},
                              {"text": "one line", "preset": "split"},
                              {"text": "x", "preset": "caption", "stroke": {}},
                              {"text": "none", "animate": "counter"}]}"##
            ),
            [
                "invalid_font_file",
                "invalid_text_style",
                "invalid_text_style",
                "invalid_text_style",
                "invalid_text_style",
                "invalid_weight",
                "invalid_exit",
                "invalid_text_style",
                "invalid_text_style",
                "invalid_text_style",
                "counter_needs_number"
            ]
        );
    }

    #[test]
    fn windows_default_to_the_end_of_the_video_and_are_clamped_to_it() {
        let t = resolve_str(
            r##"{"clips":[{"color":"#000000","length":"4s"}],
                 "text":[{"text":"Hi","from":"1s"},{"text":"Long","from":"3s","length":"5s"}]}"##,
        )
        .unwrap();
        assert_eq!(t.texts[0].length, Duration::from_secs(3));
        assert_eq!(t.texts[1].length, Duration::from_secs(1));
        assert_eq!(t.texts[0].preset, Preset::Title);
        assert_eq!(t.texts[0].animate, Animate::Fade);
    }

    #[test]
    fn every_problem_is_reported_at_once_with_its_path() {
        let issues = resolve_str(
            r##"{"clips":[{"color":"#000000","length":"2s"}],
                 "text":[{"text":"A","from":"5s","preset":"huge"}],
                 "audio":[{"sfx":"laser","at":1}],
                 "effects":[{"type":"glitch","from":"1s","to":"0.5s"}]}"##,
        )
        .unwrap_err();
        let paths: Vec<&str> = issues.iter().map(|i| i.path.as_str()).collect();
        assert!(paths.contains(&"text[0].from"), "{:?}", paths);
        assert!(paths.contains(&"text[0].preset"), "{:?}", paths);
        assert!(paths.contains(&"audio[0].sfx"), "{:?}", paths);
        assert!(paths.contains(&"effects[0]"), "{:?}", paths);
        assert!(issues.iter().all(|i| !i.hint.is_empty()));
    }

    #[test]
    fn unknown_fields_are_rejected_by_name() {
        let issue =
            parse(r##"{"clips":[{"color":"#000","length":1,"colour":"red"}]}"##).unwrap_err();
        assert_eq!(issue.code, "invalid_json");
        assert!(issue.message.contains("colour"), "{}", issue.message);
    }

    #[test]
    fn zoom_keyframes_must_not_overlap_or_leave_the_clip() {
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":"3s","zoom":[{"at":"1s","scale":2,"over":"1s"},{"at":"1.5s","scale":1}]}]}"##
            ),
            vec!["overlapping_zoom"]
        );
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":"3s","zoom":[{"at":"4s","scale":2}]}]}"##
            ),
            vec!["zoom_outside_clip"]
        );
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":"3s","zoom":[{"at":"1s","scale":0.5}]}]}"##
            ),
            vec!["invalid_scale"]
        );
    }

    #[test]
    fn zoom_auto_is_flagged_for_the_renderer() {
        let t = resolve_str(r##"{"clips":[{"color":"#000000","length":"3s","zoom":"auto"}]}"##)
            .unwrap();
        assert!(t.clips[0].auto_zoom && !t.clips[0].zoom_fallback);

        let t = resolve_str(
            r##"{"clips":[{"color":"#000000","length":"3s","zoom":{"auto":true,"fallback":"center-of-change"}}]}"##,
        )
        .unwrap();
        assert!(t.clips[0].auto_zoom && t.clips[0].zoom_fallback);
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":"3s","zoom":{"auto":true,"fallback":"middle"}},
                              {"color":"#000000","length":"3s","zoom":{"auto":false}},
                              {"color":"#000000","length":"3s","zoom":{"fallbak":"center-of-change"}}]}"##
            ),
            ["invalid_zoom"; 4]
        );
    }

    #[test]
    fn first_clip_cannot_have_a_transition() {
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":"3s","transition":{"type":"fade"}}]}"##
            ),
            vec!["transition_on_first_clip"]
        );
    }

    #[test]
    fn audio_layers_are_cut_to_the_end_of_the_video() {
        let t = resolve_str(r##"{"clips":[{"color":"#000000","length":"3s"}],"audio":[{"sfx":"riser","at":"2.5s"}]}"##).unwrap();
        assert_eq!(t.audio[0].length, Duration::from_millis(500));
        assert_eq!(t.audio[0].input, AudioInput::Sfx(Sfx::Riser));
    }

    #[test]
    fn missing_files_are_reported_relative_to_the_timeline() {
        assert_eq!(
            codes(r##"{"clips":[{"source":"nope.mp4"}]}"##),
            vec!["source_not_found"]
        );
    }

    #[test]
    fn transitions_must_fit_inside_both_clips() {
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":1},{"color":"#000000","length":1,"transition":{"type":"fade","length":3}}]}"##
            ),
            vec!["invalid_transition_length"]
        );
        // Two transitions sharing one short middle clip.
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":3},
                     {"color":"#000000","length":1,"transition":{"type":"fade","length":0.6}},
                     {"color":"#000000","length":3,"transition":{"type":"fade","length":0.6}}]}"##
            ),
            vec!["invalid_transition_length"]
        );
    }

    #[test]
    fn a_sound_effect_plays_for_the_length_asked() {
        let t = resolve_str(r##"{"clips":[{"color":"#000000","length":6}],"audio":[{"sfx":"riser","length":4},{"sfx":"boom"}]}"##).unwrap();
        assert_eq!(t.audio[0].length, Duration::from_secs(4));
        assert_eq!(t.audio[1].length, Sfx::Boom.natural_length().unwrap());
    }

    #[test]
    fn sources_must_have_the_stream_they_are_used_for_and_a_length() {
        let dir = std::env::temp_dir().join("vidcapture_timeline_streams");
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["silent.mp4", "music.mp3", "stream.webm"] {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        let probe = |p: &Path| -> Result<MediaInfo, String> {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            Ok(match name.as_str() {
                "silent.mp4" => MediaInfo {
                    duration: Some(Duration::from_secs(5)),
                    has_audio: false,
                    size: Some((640, 360)),
                },
                "music.mp3" => MediaInfo {
                    duration: Some(Duration::from_secs(5)),
                    has_audio: true,
                    size: None,
                },
                _ => MediaInfo {
                    duration: None,
                    has_audio: true,
                    size: Some((640, 360)),
                },
            })
        };
        let json = r##"{"clips":[{"source":"music.mp3"},{"source":"stream.webm"},{"source":"stream.webm","length":2}],
                        "audio":[{"source":"silent.mp4","loop":true}]}"##;
        let issues = resolve(parse(json).unwrap(), &dir, &probe).unwrap_err();
        let codes: Vec<_> = issues.iter().map(|i| (i.code, i.path.as_str())).collect();
        assert_eq!(
            codes,
            vec![
                ("no_video_stream", "clips[0].source"),
                ("unknown_length", "clips[1].to"),
                ("no_audio_stream", "audio[0].source")
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_video_picks_up_the_input_log_beside_it() {
        let dir = std::env::temp_dir().join("vidcapture_timeline_input_log");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rec.mp4"), b"").unwrap();
        std::fs::write(
            dir.join("rec.input.json"),
            r#"{"version":1,"screen":[1280,720],"moves":[[0.1,5,5]],"clicks":[],"keys":[]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("bad.mp4"), b"").unwrap();
        std::fs::write(dir.join("bad.input.json"), b"{").unwrap();
        std::fs::write(dir.join("plain.mp4"), b"").unwrap();
        let probe = |_: &Path| -> Result<MediaInfo, String> {
            Ok(MediaInfo {
                duration: Some(Duration::from_secs(10)),
                has_audio: false,
                size: Some((1280, 720)),
            })
        };
        let json = r##"{"clips":[{"source":"rec.mp4","cursor":"hide-idle","input_offset":-0.2},{"source":"plain.mp4"}]}"##;
        let t = resolve(parse(json).unwrap(), &dir, &probe).unwrap();
        let p = t.clips[0].pointer.as_ref().unwrap();
        assert_eq!(
            (p.cursor, p.offset, p.log.moves.len()),
            (Cursor::HideIdle, -0.2, 1)
        );
        assert!(t.clips[1].pointer.is_none());

        let json = r##"{"clips":[{"source":"bad.mp4"}]}"##;
        assert!(resolve(parse(json).unwrap(), &dir, &probe).is_ok());
        let json = r##"{"clips":[{"source":"bad.mp4","cursor":"show"},{"source":"plain.mp4","cursor":"show"},
                                 {"source":"rec.mp4","cursor":"spin","input_offset":5}]}"##;
        let issues = resolve(parse(json).unwrap(), &dir, &probe).unwrap_err();
        let codes: Vec<_> = issues.iter().map(|i| i.code).collect();
        assert_eq!(
            codes,
            [
                "invalid_input_log",
                "no_input_log",
                "invalid_cursor",
                "invalid_input_offset"
            ]
        );
    }

    #[test]
    fn speed_shortens_a_video_clip_and_only_a_video_clip() {
        let dir = std::env::temp_dir().join("vidcapture_timeline_speed");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("typing.mp4"), b"").unwrap();
        let probe = |_: &Path| -> Result<MediaInfo, String> {
            Ok(MediaInfo {
                duration: Some(Duration::from_secs(10)),
                has_audio: true,
                size: Some((640, 360)),
            })
        };
        let json = r##"{"clips":[{"source":"typing.mp4","from":2,"to":8,"speed":3}]}"##;
        let t = resolve(parse(json).unwrap(), &dir, &probe).unwrap();
        assert_eq!(t.clips[0].length, Duration::from_secs(2));
        assert_eq!(t.clips[0].speed, [(0.0, 3.0)]);
        // 3x over the first 3s of source (1s out), then 1x for 3s.
        let json = r##"{"clips":[{"source":"typing.mp4","from":2,"to":8,"speed":[{"at":0,"rate":3},{"at":"3s","rate":1}]}]}"##;
        let t = resolve(parse(json).unwrap(), &dir, &probe).unwrap();
        assert_eq!(t.clips[0].length, Duration::from_secs(4));
        assert_eq!(t.clips[0].speed, [(0.0, 3.0), (3.0, 1.0)]);
        // Before the first `at` the clip plays at 1.
        let json =
            r##"{"clips":[{"source":"typing.mp4","from":2,"to":8,"speed":[{"at":2,"rate":4}]}]}"##;
        let t = resolve(parse(json).unwrap(), &dir, &probe).unwrap();
        assert_eq!(t.clips[0].length, Duration::from_secs(3));
        let json = r##"{"clips":[{"source":"typing.mp4","from":2,"to":8,"speed":[{"at":2,"rate":4},{"at":1,"rate":1},{"at":7,"rate":1},{"at":3,"rate":9}]}]}"##;
        let issues = resolve(parse(json).unwrap(), &dir, &probe).unwrap_err();
        let codes: Vec<_> = issues.iter().map(|i| (i.code, i.path.as_str())).collect();
        assert_eq!(
            codes,
            vec![
                ("invalid_speed_ramp", "clips[0].speed[1].at"),
                ("invalid_speed_ramp", "clips[0].speed[2].at"),
                ("invalid_speed", "clips[0].speed[3].rate"),
            ]
        );
        let json = r##"{"clips":[{"source":"typing.mp4","speed":1e-19}]}"##;
        let issues = resolve(parse(json).unwrap(), &dir, &probe).unwrap_err();
        assert_eq!(issues[0].code, "invalid_speed");
        let json = r##"{"clips":[{"source":"typing.mp4","speed":20},{"color":"#000000","length":1,"speed":2}]}"##;
        let issues = resolve(parse(json).unwrap(), &dir, &probe).unwrap_err();
        let codes: Vec<_> = issues.iter().map(|i| (i.code, i.path.as_str())).collect();
        assert_eq!(
            codes,
            vec![
                ("invalid_speed", "clips[0].speed"),
                ("speed_needs_video", "clips[1].speed")
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn warning_codes(json: &str) -> Vec<(&'static str, String)> {
        warnings(&resolve_str(json).unwrap())
            .into_iter()
            .map(|i| (i.code, i.path))
            .collect()
    }

    #[test]
    fn warnings_flag_texts_cropped_or_on_a_bar() {
        assert_eq!(
            warning_codes(
                r##"{"clips":[{"color":"#000000","length":6}],
                     "bars":[{"position":"center","height":100,"from":3}],
                     "text":[{"text":"Top","from":0,"length":2,"position":"top","offset":[0,-0.06],"animate":"none"},
                             {"text":"Band","from":2,"length":2,"position":"center"},
                             {"text":"Inside","from":4,"length":2,"position":"bottom"}]}"##
            ),
            vec![
                ("outside_safe_zone", "text[0]".to_string()),
                ("text_on_bar", "text[1]".to_string())
            ]
        );
    }

    #[test]
    fn warnings_flag_texts_that_read_badly() {
        assert_eq!(
            warning_codes(
                r##"{"clips":[{"color":"#000000","length":6}],
                     "text":[{"text":"Hi","from":0,"to":3,"animate":"none"},
                             {"text":"Four words read slowly","from":1,"to":2,"position":"top"},
                             {"text":"Same spot","from":2,"to":5}]}"##
            ),
            vec![
                ("text_too_short", "text[1]".to_string()),
                ("text_overlap", "text[2]".to_string())
            ]
        );
        assert_eq!(
            warning_codes(
                r##"{"size":"1080x1920","clips":[{"color":"#000000","length":4}],
                     "text":[{"text":"Low","from":1,"preset":"lower-third"}]}"##
            ),
            vec![
                ("empty_first_frame", "clips[0]".to_string()),
                ("text_under_feed_ui", "text[0]".to_string())
            ]
        );
        // Same alignment, different heights: neither overlaps nor sits low.
        assert_eq!(
            warning_codes(
                r##"{"size":"1080x1920","clips":[{"color":"#000000","length":4}],
                     "text":[{"text":"Go","from":0,"animate":"none","preset":"subtitle"},
                             {"text":"Now","from":0,"preset":"title"}]}"##
            ),
            vec![]
        );
        assert_eq!(
            warning_codes(
                r##"{"clips":[{"color":"#000000","length":4}],
                     "text":[{"text":"Go","from":0,"animate":"none","preset":"subtitle"},
                             {"text":"Under","from":1,"preset":"caption"}]}"##
            ),
            vec![]
        );
    }

    #[test]
    fn hostile_values_are_issues_not_panics() {
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":2}],"text":[{"text":"x","color":"#aébcd"}]}"##
            ),
            vec!["invalid_color"]
        );
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":2,"zoom":[{"at":0,"scale":2,"over":1e17},{"at":1,"scale":1}]}]}"##
            ),
            vec!["invalid_time"]
        );
        assert_eq!(
            codes(r##"{"font":"Inter, sans-serif","clips":[{"color":"#000000","length":2}]}"##),
            vec!["invalid_font"]
        );
    }

    #[test]
    fn ass_colors_convert_from_hex_and_alpha() {
        assert_eq!(
            parse_ass_color("#D97757"),
            Some(AssColor {
                r: 0xD9,
                g: 0x77,
                b: 0x57,
                alpha: 0
            })
        );
        assert_eq!(parse_ass_color("black@0.5").map(|c| c.alpha), Some(128));
        assert_eq!(parse_ass_color("red"), None);
        assert_eq!(parse_ass_color("#12345"), None);
    }

    #[test]
    fn effect_and_bar_options_are_checked_against_their_type() {
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":4}],
                    "bars":[{"position":"center","animate":"close"},
                            {"animate":"slide","over":3},
                            {"color":["#000000"]},
                            {"position":"top","direction":"right"}],
                    "text":[{"text":"a","position":"bar-top"}],
                    "effects":[{"type":"grain","strength":2},
                               {"type":"blur","frequency":2},
                               {"type":"color-grade","preset":"sepia"},
                               {"type":"spotlight"},
                               {"type":"zoom-punch","fade_in":0.1},
                               {"type":"mono","fade_in":3,"fade_out":3},
                               {"type":"blur","preset":"warm"}]}"##
            ),
            [
                "invalid_animate",
                "invalid_animate",
                "invalid_color",
                "invalid_animate",
                "no_bar_for_text",
                "invalid_effect_option",
                "invalid_effect_option",
                "invalid_effect_option",
                "invalid_effect_option",
                "invalid_effect_option",
                "invalid_effect_option",
                "invalid_effect_option",
            ]
        );
    }

    #[test]
    fn measured_text_needs_its_font_file_and_rounds_only_boxes() {
        assert_eq!(
            codes(
                r##"{"clips":[{"color":"#000000","length":2}],"text":[
                    {"text":"a","preset":"badge","radius":12},
                    {"text":"a","radius":12},
                    {"text":"a","animate":"ticker","marker":"#ff00"},
                    {"text":"a\nb","preset":"split","animate":"chars-up"},
                    {"text":"a","animate":"ticker","exit":"pop"}]}"##
            ),
            [
                "needs_font_file",
                "invalid_text_style",
                "invalid_color",
                "invalid_text_style",
                "invalid_text_style",
            ]
        );
    }

    #[test]
    fn schema_is_valid_json_and_names_every_top_level_field() {
        let schema: serde_json::Value = serde_json::from_str(SCHEMA).unwrap();
        for field in [
            "size",
            "fps",
            "background",
            "frame",
            "font",
            "fonts",
            "clips",
            "text",
            "bars",
            "audio",
            "effects",
            "snap_to_beats",
        ] {
            assert!(
                schema["properties"].get(field).is_some(),
                "schema lacks {}",
                field
            );
        }
    }
}
