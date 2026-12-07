//! Compose: compiles a validated [`Timeline`] into one ffmpeg command and the
//! ASS subtitle document its text is drawn from.
//!
//! Pure functions only: nothing here runs ffmpeg or touches the filesystem, so
//! every command shape is testable on any host. The ffmpeg behaviour these
//! filters rely on is recorded in the skill's `references/trailer-render.md`.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::ffmpeg::{escape_filter_value, format_seconds};
use crate::timeline::{
    Animate, AssColor, AudioInput, AudioLayer, Backdrop, Bar, BarAnimate, BarPosition, Clip,
    ClipInput, Cursor, Ease, EffectKind, Exit, Fit, Frame, Grade, Preset, Sfx, Text, TextShadow,
    Timeline, Titlebar, ZoomKey, source_time,
};

/// Where the caller copies the timeline's `fonts` for the ASS document at
/// `ass`, so libass finds them by family name.
pub fn fonts_dir(ass: &Path) -> std::path::PathBuf {
    ass.with_extension("fonts")
}

/// Rendering quality: the final file, or a quick low-resolution check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Final,
    Preview,
}

/// Height a preview is scaled to.
const PREVIEW_HEIGHT: u32 = 360;
const PREVIEW_FPS: u32 = 15;
const AUDIO_FORMAT: &str = "aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo";

/// Build the ffmpeg command that renders `timeline` to `output`.
///
/// `ass_path` is where the caller wrote [`build_ass`]'s document; `None` when
/// the timeline has no text.
pub fn build_render_command(
    timeline: &Timeline,
    ass_path: Option<&Path>,
    output: &Path,
    quality: Quality,
) -> Command {
    let mut cmd = render_graph(timeline, ass_path, quality);
    cmd.args(["-map", "[vout]", "-map", "[aout]"]);

    let (preset, crf) = match quality {
        Quality::Final => ("veryfast", "20"),
        Quality::Preview => ("ultrafast", "30"),
    };
    cmd.args([
        "-c:v", "libx264", "-preset", preset, "-crf", crf, "-pix_fmt", "yuv420p",
    ]);
    cmd.args(["-c:a", "aac", "-b:a", "192k"]);
    cmd.args(["-t", &format_seconds(timeline.duration())]);
    cmd.args(["-movflags", "+faststart"]);
    cmd.arg(output);
    cmd
}

/// ffmpeg with every input and the `-filter_complex` graph that ends in
/// `[vout]` and `[aout]`, for the caller to map to its outputs.
pub fn render_graph(timeline: &Timeline, ass_path: Option<&Path>, quality: Quality) -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-y", "-hide_banner"]);

    let mut next_input = 0usize;
    let mut clip_inputs = Vec::new();
    for clip in &timeline.clips {
        let length = format_seconds(clip.length);
        match &clip.input {
            ClipInput::Video { path, start, .. } => {
                let range = format_seconds(Duration::from_secs_f64(source_time(
                    &clip.speed,
                    clip.length.as_secs_f64(),
                )));
                cmd.args(["-ss", &format_seconds(*start), "-t", &range])
                    .arg("-i")
                    .arg(path);
            }
            ClipInput::Image { path, .. } => {
                cmd.args([
                    "-loop",
                    "1",
                    "-framerate",
                    &timeline.fps.to_string(),
                    "-t",
                    &length,
                ])
                .arg("-i")
                .arg(path);
            }
            ClipInput::Color { .. } => {
                clip_inputs.push(None);
                continue;
            }
        }
        clip_inputs.push(Some(next_input));
        next_input += 1;
    }

    let mut audio_inputs = Vec::new();
    for layer in &timeline.audio {
        match &layer.input {
            AudioInput::File {
                path,
                start,
                looped,
            } => {
                if *looped {
                    cmd.args(["-stream_loop", "-1"]);
                }
                cmd.args([
                    "-ss",
                    &format_seconds(*start),
                    "-t",
                    &format_seconds(layer.length),
                ])
                .arg("-i")
                .arg(path);
                audio_inputs.push(Some(next_input));
                next_input += 1;
            }
            AudioInput::Sfx(_) => audio_inputs.push(None),
        }
    }

    let backdrop_input = match &timeline.backdrop {
        Some(Backdrop::Image(path)) => {
            cmd.args([
                "-loop",
                "1",
                "-framerate",
                &timeline.fps.to_string(),
                "-t",
                &format_seconds(timeline.duration()),
            ])
            .arg("-i")
            .arg(path);
            Some(next_input)
        }
        _ => None,
    };

    let graph = build_render_filter(
        timeline,
        &clip_inputs,
        &audio_inputs,
        backdrop_input,
        ass_path,
        quality,
    );
    cmd.arg("-filter_complex").arg(graph);
    cmd
}

/// Where a framed clip's window sits, in pixels of the output frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub x: u32,
    pub y: u32,
    /// Size of the footage inside the window.
    pub w: u32,
    pub h: u32,
    /// Height of the title bar above the footage; 0 without one.
    pub bar: u32,
}

/// The window for footage of `source` size: as large as fits inside the
/// padding, at the footage's own aspect ratio, centered.
pub fn window(frame: &Frame, source: Option<(u32, u32)>, w: u32, h: u32) -> Window {
    let even = |v: f64| ((v / 2.0).floor() as u32 * 2).max(2);
    let pad = frame.padding * w.min(h) as f64;
    let bar = if frame.titlebar.is_some() {
        even(h as f64 * 0.032)
    } else {
        0
    };
    let (sw, sh) = source.unwrap_or((w, h));
    let aspect = sw as f64 / sh as f64;
    let room_w = w as f64 - 2.0 * pad;
    let room_h = h as f64 - 2.0 * pad - bar as f64;
    let cw = even(room_w.min(room_h * aspect));
    let ch = even(cw as f64 / aspect);
    Window {
        x: (w - cw) / 2,
        y: (h - ch - bar) / 2,
        w: cw,
        h: ch,
        bar,
    }
}

/// A source that draws its first frame once and repeats it for `length`:
/// `geq` and `gblur` are slow per frame, and these images never change.
fn still(source: &str, length: &str) -> String {
    format!("{source},trim=end_frame=1,loop=loop=-1:size=1,trim=duration={length}")
}

/// `geq` coverage (0..1) of a rounded rectangle at `x`,`y` of size `w`x`h`.
fn rounded(x: i64, y: i64, w: i64, h: i64, r: i64) -> String {
    let r = r.min(w / 2).min(h / 2).max(0);
    format!(
        "clip({r}-hypot(max(max({}-X,X-{}),0),max(max({}-Y,Y-{}),0))+1,0,1)",
        x + r,
        x + w - 1 - r,
        y + r,
        y + h - 1 - r
    )
}

/// A linear gradient through evenly spaced `colors` at a CSS `angle`.
fn gradient_source(colors: &[AssColor], angle: f64, w: u32, h: u32, fps: u32) -> String {
    let (dx, dy) = (angle.to_radians().sin(), -angle.to_radians().cos());
    let reach = (w as f64 * dx.abs() + h as f64 * dy.abs()).max(1.0);
    let p = format!("(0.5+((X-W/2)*{dx:.4}+(Y-H/2)*{dy:.4})/{reach:.1})");
    let n = colors.len() - 1;
    // A pixel of noise dithers the 8-bit steps a dark gradient bands into.
    let channel = |get: fn(&AssColor) -> u8| {
        let mut e = format!("{}+random(0)*2-1", get(&colors[0]));
        for k in 0..n {
            let d = get(&colors[k + 1]) as i32 - get(&colors[k]) as i32;
            if d != 0 {
                write!(e, "+{d}*clip({p}*{n}-{k},0,1)").unwrap();
            }
        }
        e
    };
    format!(
        "color=c=black:s={w}x{h}:r={fps}:d=1,format=rgb24,geq=r='{}':g='{}':b='{}'",
        channel(|c| c.r),
        channel(|c| c.g),
        channel(|c| c.b)
    )
}

/// The parts that put clip `i` (ffmpeg input `k`) in a window over `[bg<i>]`,
/// ending in `[f<i>]`: the footage with its title bar and border, its corners
/// rounded by an alpha mask, over a blurred shadow.
#[allow(clippy::too_many_arguments)]
fn framed(
    parts: &mut Vec<String>,
    i: usize,
    k: usize,
    speed: &str,
    frame: &Frame,
    source: Option<(u32, u32)>,
    t: &Timeline,
    length: &str,
) {
    let fps = t.fps;
    let win = window(frame, source, t.width, t.height);
    let (cw, wh) = (win.w, win.h + win.bar);
    let r = frame.radius as i64;
    let image = |size: (i64, i64), format: &str, geq: String| {
        still(
            &format!(
                "color=c=black:s={}x{}:r={fps}:d=1,format={format},geq={geq}",
                size.0, size.1
            ),
            length,
        )
    };

    // An unknown size gets the frame's aspect: fit inside it rather than stretch.
    let fit = if source.is_some() {
        String::new()
    } else {
        format!(
            ":force_original_aspect_ratio=decrease,pad={}:{}:(ow-iw)/2:(oh-ih)/2",
            win.w, win.h
        )
    };
    let mut window_chain = format!(
        "[{k}:v]{speed}scale={}:{}{fit},fps={fps},format=yuv420p",
        win.w, win.h
    );
    if win.bar > 0 {
        write!(window_chain, ",pad={cw}:{wh}:0:{}:color=0x2c2c30", win.bar).unwrap();
    }
    parts.push(format!("{window_chain}[w{i}]"));
    let mut current = format!("w{i}");

    let mut decor = Vec::new();
    if frame.titlebar == Some(Titlebar::Macos) {
        let b = win.bar as f64;
        let (cy, rr) = (b / 2.0, b * 0.18);
        let cx: Vec<f64> = (0..3).map(|n| b * 0.65 + n as f64 * b * 0.6).collect();
        let dot = |n: usize| format!("clip({rr:.1}-hypot(X-{:.1},Y-{cy:.1})+1,0,1)", cx[n]);
        let split = |a: u8, b: u8, c: u8| {
            format!(
                "if(lt(X,{:.1}),{a},if(lt(X,{:.1}),{b},{c}))",
                (cx[0] + cx[1]) / 2.0,
                (cx[1] + cx[2]) / 2.0
            )
        };
        decor.push(image(
            (cw as i64, win.bar as i64),
            "rgba",
            format!(
                "r='{}':g='{}':b='{}':a='255*({}+{}+{})'",
                split(0xff, 0xfe, 0x28),
                split(0x5f, 0xbc, 0xc8),
                split(0x57, 0x2e, 0x40),
                dot(0),
                dot(1),
                dot(2)
            ),
        ));
    }
    if let Some(c) = frame.border {
        let bw = (t.height as i64 / 540).max(1);
        decor.push(image(
            (cw as i64, wh as i64),
            "rgba",
            format!(
                "r={}:g={}:b={}:a='{}*({}-{})'",
                c.r,
                c.g,
                c.b,
                255 - c.alpha as i64,
                rounded(0, 0, cw as i64, wh as i64, r),
                rounded(
                    bw,
                    bw,
                    cw as i64 - 2 * bw,
                    wh as i64 - 2 * bw,
                    (r - bw).max(0)
                )
            ),
        ));
    }
    for (n, source) in decor.into_iter().enumerate() {
        parts.push(format!("{source}[d{i}_{n}]"));
        parts.push(format!("[{current}][d{i}_{n}]overlay=0:0[w{i}_{n}]"));
        current = format!("w{i}_{n}");
    }

    parts.push(format!(
        "{}[m{i}]",
        image(
            (cw as i64, wh as i64),
            "gray",
            format!("lum='255*{}'", rounded(0, 0, cw as i64, wh as i64, r))
        )
    ));
    parts.push(format!("[{current}][m{i}]alphamerge[wa{i}]"));

    let mut under = format!("bg{i}");
    if frame.shadow_opacity > 0.0 {
        let blur = frame.shadow_blur as i64;
        let m = 2 * blur;
        let mut shadow = format!(
            "color=c=black:s={}x{}:r={fps}:d=1,format=yuva444p,geq=lum=16:cb=128:cr=128:a='{:.1}*{}'",
            cw as i64 + 2 * m,
            wh as i64 + 2 * m,
            255.0 * frame.shadow_opacity,
            rounded(m, m, cw as i64, wh as i64, r)
        );
        if blur > 0 {
            write!(shadow, ",gblur=sigma={}", blur as f64 / 2.0).unwrap();
        }
        parts.push(format!("{}[s{i}]", still(&shadow, length)));
        let (ox, oy) = frame.shadow_offset;
        parts.push(format!(
            "[bg{i}][s{i}]overlay={}:{}[bs{i}]",
            win.x as i64 - m + ox as i64,
            win.y as i64 - m + oy as i64
        ));
        under = format!("bs{i}");
    }
    parts.push(format!("[{under}][wa{i}]overlay={}:{}[f{i}]", win.x, win.y));
}

/// `setpts` that plays a clip at its speed steps; nothing at normal speed.
fn video_speed(speed: &[(f64, f64)]) -> String {
    match speed {
        [(_, rate)] if *rate == 1.0 => String::new(),
        [(_, rate)] => format!("setpts=(PTS-STARTPTS)/{},", rate),
        _ => {
            // Each step starts where the steps before it end, on the clip's clock.
            let t = "(T-STARTT)";
            let (mut expr, mut out) = (String::new(), 0.0);
            for (k, &(at, rate)) in speed.iter().enumerate() {
                let piece = format!("{}+({t}-{})/{rate}", round3(out), round3(at));
                match speed.get(k + 1) {
                    Some(&(end, _)) => {
                        write!(expr, "if(lt({t},{}),{piece},", round3(end)).unwrap();
                        out += (end - at) / rate;
                    }
                    None => expr.push_str(&piece),
                }
            }
            expr.push_str(&")".repeat(speed.len() - 1));
            format!("setpts='({expr})/TB',")
        }
    }
}

/// Filters on a clip's source frames, before anything scales them: the
/// redrawn cursor (on the source's own clock), then the speed change.
fn source_filters(clip: &Clip) -> String {
    let cursor = clip
        .pointer
        .as_ref()
        .and_then(|p| p.ass.as_ref())
        .map_or(String::new(), |ass| {
            format!(
                "ass=filename={},",
                escape_filter_value(&ass.to_string_lossy())
            )
        });
    cursor + &video_speed(&clip.speed)
}

/// A clip's sound from input `k`, kept in step with [`video_speed`]: one
/// `atempo` chain, or the source split at each speed step, each part
/// retimed, and joined again.
fn audio_speed(parts: &mut Vec<String>, i: usize, k: usize, speed: &[(f64, f64)]) -> String {
    if let [(_, rate)] = speed {
        return format!("[{k}:a]{}", atempo(*rate));
    }
    let labels: String = (0..speed.len()).map(|j| format!("[as{i}_{j}]")).collect();
    parts.push(format!("[{k}:a]asplit={}{labels}", speed.len()));
    for (j, &(at, rate)) in speed.iter().enumerate() {
        let end = speed
            .get(j + 1)
            .map_or(String::new(), |s| format!(":end={}", round3(s.0)));
        parts.push(format!(
            "[as{i}_{j}]atrim=start={}{end},asetpts=PTS-STARTPTS,{}{AUDIO_FORMAT}[at{i}_{j}]",
            round3(at),
            atempo(rate)
        ));
    }
    let joined: String = (0..speed.len()).map(|j| format!("[at{i}_{j}]")).collect();
    parts.push(format!("{joined}concat=n={}:v=0:a=1[ar{i}]", speed.len()));
    format!("[ar{i}]")
}

/// `atempo` chained in steps of at most 2: ffmpeg before 4.3 caps one
/// `atempo` there.
fn atempo(mut speed: f64) -> String {
    let mut chain = String::new();
    while speed > 2.0 {
        chain.push_str("atempo=2,");
        speed /= 2.0;
    }
    if speed != 1.0 {
        chain.push_str(&format!("atempo={},", speed));
    }
    chain
}

/// The whole `-filter_complex` graph: clips joined into `[vout]`/`[aout]`.
///
/// `clip_inputs` and `audio_inputs` give the ffmpeg input index of each clip
/// and audio layer, `None` for the ones generated inside the graph;
/// `backdrop_input` that of a background image.
///
/// shortcut: the graph is passed inline; a timeline with hundreds of layers
/// could pass Windows' 32k command-line limit, then switch to a script file.
pub fn build_render_filter(
    t: &Timeline,
    clip_inputs: &[Option<usize>],
    audio_inputs: &[Option<usize>],
    backdrop_input: Option<usize>,
    ass_path: Option<&Path>,
    quality: Quality,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let (w, h, fps) = (t.width, t.height, t.fps);
    let total = format_seconds(t.duration());

    // One backdrop for the whole video, cut per clip, so an aurora keeps
    // turning across cuts.
    let on_backdrop = |c: &Clip| {
        !matches!(c.input, ClipInput::Color { .. })
            && (c.frame.is_some() || (t.backdrop.is_some() && c.fit == Fit::Contain))
    };
    let uses = t.clips.iter().filter(|c| on_backdrop(c)).count();
    if let (Some(backdrop), true) = (&t.backdrop, uses > 0) {
        let source = match backdrop {
            Backdrop::Gradient { colors, angle } => {
                still(&gradient_source(colors, *angle, w, h, fps), &total)
            }
            Backdrop::Aurora(colors) => {
                let mut src = format!(
                    "gradients=s={w}x{h}:r={fps}:d={total}:n={}:x0=0:y0=0:x1={w}:y1={h}:speed=0.003",
                    colors.len()
                );
                for (k, c) in colors.iter().enumerate() {
                    write!(src, ":c{}=0x{:02x}{:02x}{:02x}", k, c.r, c.g, c.b).unwrap();
                }
                src
            }
            Backdrop::Image(_) => format!(
                "[{}:v]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},fps={fps}",
                backdrop_input.expect("an image backdrop has an input")
            ),
        };
        let outs: String = (0..uses).map(|j| format!("[bgs{}]", j)).collect();
        parts.push(format!("{source},format=yuv420p,split={uses}{outs}"));
    }
    let spans = t.spans();
    let mut next_backdrop = 0;

    // Each clip becomes [v<i>] and [a<i>], already at the output's size,
    // frame rate, and audio format. Video is on concat's timebase (AVTB), so
    // xfade can follow a concat: it needs both inputs on the same timebase.
    for (i, clip) in t.clips.iter().enumerate() {
        let length = format_seconds(clip.length);
        let source = match (&clip.input, clip_inputs[i]) {
            (ClipInput::Color { color }, _) => {
                format!("color=c={}:s={}x{}:r={}:d={}", color, w, h, fps, length)
            }
            (_, Some(k)) if on_backdrop(clip) => {
                let bg = if t.backdrop.is_some() {
                    next_backdrop += 1;
                    format!(
                        "[bgs{}]trim=start={}:duration={length},setpts=PTS-STARTPTS",
                        next_backdrop - 1,
                        format_seconds(spans[i].2)
                    )
                } else {
                    format!("color=c={}:s={w}x{h}:r={fps}:d={length}", t.background)
                };
                parts.push(format!("{bg}[bg{i}]"));
                let speed = source_filters(clip);
                match &clip.frame {
                    Some(frame) => {
                        let size = match &clip.input {
                            ClipInput::Video { size, .. } | ClipInput::Image { size, .. } => *size,
                            ClipInput::Color { .. } => None,
                        };
                        framed(&mut parts, i, k, &speed, frame, size, t, &length)
                    }
                    None => {
                        parts.push(format!(
                            "[{k}:v]{speed}scale={w}:{h}:force_original_aspect_ratio=decrease,fps={fps}[c{i}]"
                        ));
                        parts.push(format!("[bg{i}][c{i}]overlay=(W-w)/2:(H-h)/2[f{i}]"));
                    }
                }
                format!("[f{i}]null")
            }
            (_, Some(k)) => {
                let fit = match clip.fit {
                    Fit::Contain => format!(
                        "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color={}",
                        t.background
                    ),
                    Fit::Cover => {
                        format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}")
                    }
                };
                format!("[{}:v]{}{},fps={}", k, source_filters(clip), fit, fps)
            }
            (_, None) => unreachable!("file clips always have an input"),
        };
        parts.push(format!(
            "{},setsar=1,format=yuv420p{},settb=AVTB[v{}]",
            source,
            zoom_filter(&clip.zoom, w, h),
            i
        ));

        let audio = match (&clip.input, clip_inputs[i]) {
            (
                ClipInput::Video {
                    has_audio: true, ..
                },
                Some(k),
            ) => {
                let source = audio_speed(&mut parts, i, k, &clip.speed);
                format!("{source}{AUDIO_FORMAT},volume={},apad", clip.volume)
            }
            _ => format!("anullsrc=r=48000:cl=stereo,{}", AUDIO_FORMAT),
        };
        parts.push(format!("{},atrim=duration={}[a{}]", audio, length, i));
    }

    // Join the clips in order: xfade/acrossfade where a transition overlaps
    // two clips, concat otherwise.
    let mut joined = Duration::ZERO;
    let (mut v, mut a) = ("v0".to_string(), "a0".to_string());
    for (i, clip) in t.clips.iter().enumerate() {
        if i == 0 {
            joined = clip.length;
            continue;
        }
        let (nv, na) = (format!("vj{}", i), format!("aj{}", i));
        match clip.transition {
            Some(tr) => {
                parts.push(format!(
                    "[{v}][v{i}]xfade=transition={}:duration={}:offset={}[{nv}]",
                    tr.kind,
                    format_seconds(tr.length),
                    format_seconds(joined - tr.length)
                ));
                parts.push(format!(
                    "[{a}][a{i}]acrossfade=d={}[{na}]",
                    format_seconds(tr.length)
                ));
                joined = joined + clip.length - tr.length;
            }
            None => {
                parts.push(format!(
                    "[{v}][{a}][v{i}][a{i}]concat=n=2:v=1:a=1[{nv}][{na}]"
                ));
                joined += clip.length;
            }
        }
        (v, a) = (nv, na);
    }

    // Bars: a color strip overlaid for its window.
    for (j, bar) in t.bars.iter().enumerate() {
        let hh = bar.height;
        let rest = match bar.position {
            BarPosition::Top => 0,
            BarPosition::Center => (h - hh) / 2,
            BarPosition::Bottom => h - hh,
        };
        let (a0, a1) = (
            bar.start.as_secs_f64(),
            (bar.start + bar.length).as_secs_f64(),
        );
        let d = bar
            .over
            .map_or((bar.length.as_secs_f64() / 3.0).min(0.35), |o| {
                o.as_secs_f64()
            });
        let enter = ease(Ease::Smooth, &progress(a0, d));
        let leave = ease(Ease::Smooth, &progress(a1 - d, d));
        let x = match bar.animate {
            BarAnimate::Slide => format!("'if(lt(t,{a0:.3}+{d:.3}),-W+W*{enter},W*{leave})'"),
            BarAnimate::SlideRight => format!("'if(lt(t,{a0:.3}+{d:.3}),W-W*{enter},-W*{leave})'"),
            _ => "0".to_string(),
        };
        let y = match (bar.animate, bar.position) {
            (BarAnimate::Close, BarPosition::Top) => format!("'-{hh}*(1-{enter}+{leave})'"),
            (BarAnimate::Close, _) => format!("'H-{hh}*({enter}-{leave})'"),
            _ => rest.to_string(),
        };
        // The accent runs along the edge that faces the picture.
        let accent = bar.accent.as_ref().map_or(String::new(), |(c, aw)| {
            let edges: &[u32] = match bar.position {
                BarPosition::Top => &[hh.saturating_sub(*aw)],
                BarPosition::Bottom => &[0],
                BarPosition::Center => &[0, hh.saturating_sub(*aw)],
            };
            edges
                .iter()
                .map(|y| format!(",drawbox=x=0:y={y}:w=iw:h={aw}:color={c}:t=fill:replace=1"))
                .collect()
        });
        let source = match bar.gradient {
            None => format!(
                "color=c={}:s={}x{}:r={}:d={},format=rgba{accent}",
                bar.color, w, hh, fps, total
            ),
            Some([outer, inner]) => {
                // p runs 0 at the outer edge to 1 at the inner one.
                let p = match bar.position {
                    BarPosition::Bottom => "(H-1-Y)/H",
                    _ => "Y/H",
                };
                let mix = |o: u8, i: u8| format!("{o}+({})*{p}", i as i32 - o as i32);
                still(
                    &format!(
                        "color=c=black:s={w}x{hh}:r={fps}:d=1,format=rgba,geq=r='{}':g='{}':b='{}':a='{}'{accent}",
                        mix(outer.r, inner.r),
                        mix(outer.g, inner.g),
                        mix(outer.b, inner.b),
                        mix(255 - outer.alpha, 255 - inner.alpha)
                    ),
                    &total,
                )
            }
        };
        parts.push(format!("{source}[bar{j}]"));
        let nv = format!("vb{}", j);
        parts.push(format!(
            "[{v}][bar{j}]overlay=x={x}:y={y}:enable='between(t,{a0:.3},{a1:.3})'[{nv}]"
        ));
        v = nv;
    }

    // Text, then effects over everything, then the output format.
    let mut chain = Vec::new();
    if let Some(ass) = ass_path {
        let mut filter = format!(
            "ass=filename={}",
            escape_filter_value(&ass.to_string_lossy())
        );
        if !t.fonts.is_empty() {
            write!(
                filter,
                ":fontsdir={}",
                escape_filter_value(&fonts_dir(ass).to_string_lossy())
            )
            .unwrap();
        }
        chain.push(filter);
    }
    for (j, e) in t.effects.iter().enumerate() {
        let (a0, a1) = (e.start.as_secs_f64(), (e.start + e.length).as_secs_f64());
        let on = format!("enable='between(t,{a0:.3},{a1:.3})'");
        let sv = e.strength;
        let (fi, fo) = (e.fade_in.as_secs_f64(), e.fade_out.as_secs_f64());
        // 0..1 over the window: ramps up over fade_in, down over fade_out.
        let fade = |t: &str| {
            let mut f = String::from("1");
            if fi > 0.0 {
                write!(f, "*clip(({t}-{a0:.3})/{fi:.3},0,1)").unwrap();
            }
            if fo > 0.0 {
                write!(f, "*clip(({a1:.3}-{t})/{fo:.3},0,1)").unwrap();
            }
            f
        };
        let faded = fi > 0.0 || fo > 0.0;
        // Effects whose strength scales the effect itself; the rest are
        // mixed with the untouched picture by `strength`.
        let (fx, mixed) = match e.kind {
            EffectKind::Glitch => {
                let s = round3((w / 120).max(2) as f64 * sv);
                (
                    vec![
                        format!("rgbashift=rh=-{s:.0}:bh={s:.0}"),
                        format!("noise=alls={}:allf=t", round3(40.0 * sv)),
                    ],
                    false,
                )
            }
            EffectKind::Flash => (
                vec![format!(
                    "eq=brightness='{}*(1-clip((t-{a0:.3})/{:.3},0,1))':eval=frame",
                    round3(0.6 * sv),
                    e.length.as_secs_f64()
                )],
                false,
            ),
            EffectKind::Grain => (
                vec![format!("noise=alls={}:allf=t+u", round3(18.0 * sv))],
                false,
            ),
            EffectKind::Blur => (vec![format!("gblur=sigma={}", round3(20.0 * sv))], false),
            EffectKind::Chromatic => {
                let s = ((w as f64 / 320.0) * sv).round();
                (vec![format!("rgbashift=rh=-{s}:bh={s}")], false)
            }
            EffectKind::Vignette => (vec!["vignette=angle=PI/4".to_string()], true),
            EffectKind::Mono => (vec!["hue=s=0".to_string()], true),
            EffectKind::MotionBlur => (vec!["tmix=frames=3".to_string()], true),
            EffectKind::ColorGrade => (
                vec![match e
                    .grade
                    .as_ref()
                    .expect("validated: color-grade has a grade")
                {
                    Grade::Lut(path) => {
                        format!(
                            "lut3d=file={}",
                            escape_filter_value(&path.to_string_lossy())
                        )
                    }
                    Grade::TealOrange => "colorbalance=rs=-0.1:bs=0.12:rh=0.1:bh=-0.1".to_string(),
                    Grade::Warm => "colorbalance=rm=0.08:bm=-0.08:rh=0.05:bh=-0.05".to_string(),
                    Grade::Cool => "colorbalance=rm=-0.06:bm=0.08:rh=-0.04:bh=0.05".to_string(),
                    Grade::Contrast => "eq=contrast=1.15:saturation=1.15".to_string(),
                }],
                true,
            ),
            // Built below from their own sources.
            EffectKind::Shake
            | EffectKind::ZoomPunch
            | EffectKind::LightLeak
            | EffectKind::Spotlight => (vec![], true),
        };
        // An effect at full strength without fades stays a filter in the
        // chain, gated by `enable`, exactly as before strength existed.
        if !faded && !fx.is_empty() && (!mixed || sv == 1.0) {
            chain.extend(fx.iter().map(|f| format!("{f}:{on}")));
            continue;
        }
        if !chain.is_empty() {
            parts.push(format!("[{v}]{}[vc{j}]", chain.join(",")));
            chain.clear();
            v = format!("vc{j}");
        }
        parts.push(format!("[{v}]split=2[ea{j}][eb{j}]"));
        let len = round3(e.length.as_secs_f64());
        let effect = match e.kind {
            EffectKind::Shake => {
                // A copy 2% (+2px) larger moves up to 1% per axis inside the frame, so no border shows.
                let (mx, my) = (round3(w as f64 * 0.01 * sv), round3(h as f64 * 0.01 * sv));
                let f = e.frequency;
                let k = fade("t");
                format!(
                    "[eb{j}]scale=trunc(iw*1.02/2)*2+2:trunc(ih*1.02/2)*2+2,crop={w}:{h}:x='(iw-ow)/2+{mx}*{k}*sin(t*{:.2})':y='(ih-oh)/2+{my}*{k}*cos(t*{:.2})'[ef{j}]",
                    53.0 * f,
                    47.0 * f
                )
            }
            EffectKind::ZoomPunch => {
                let half = e.length / 2;
                let key = |at: Duration, scale: f64| crate::timeline::ZoomKey {
                    at,
                    over: half,
                    scale,
                    center: None,
                    ease: Ease::Smooth,
                };
                let keys = [key(e.start, 1.0 + 0.04 * sv), key(e.start + half, 1.0)];
                format!("[eb{j}]{}[ef{j}]", &zoom_filter(&keys, w, h)[1..])
            }
            EffectKind::LightLeak => {
                // A warm glow drawn once, drifting across the frame.
                let glow = format!(
                    "color=c=black:s={w}x{h}:r={fps}:d=1,format=rgba,geq=r=255:g=150:b=70:a='210*pow(clip(1-hypot(X-W/2,Y-H/3)/(W/2),0,1),2)'"
                );
                parts.push(format!(
                    "{},setpts=PTS+{a0:.3}/TB[lk{j}]",
                    still(&glow, &len.to_string())
                ));
                format!(
                    "[eb{j}][lk{j}]overlay=x='-W/2+W*(t-{a0:.3})/{len}':y=0:eof_action=pass[ef{j}]"
                )
            }
            EffectKind::Spotlight => {
                let (r, radius) = e.spot.expect("validated: spotlight has a rect");
                let px = |f: f64, of: u32| (f * of as f64).round() as i64;
                let lit = rounded(
                    px(r[0], w),
                    px(r[1], h),
                    px(r[2], w),
                    px(r[3], h),
                    radius as i64,
                );
                let mask = format!(
                    "color=c=black:s={w}x{h}:r={fps}:d=1,format=rgba,geq=r=0:g=0:b=0:a='170*(1-{lit})',gblur=sigma=10"
                );
                parts.push(format!(
                    "{},setpts=PTS+{a0:.3}/TB[sp{j}]",
                    still(&mask, &len.to_string())
                ));
                format!("[eb{j}][sp{j}]overlay=eof_action=pass[ef{j}]")
            }
            _ => format!("[eb{j}]{}[ef{j}]", fx.join(",")),
        };
        parts.push(effect);
        // The weight of the effect in the mix: strength for mixed effects,
        // and the fades for all. Outside its window `enable` passes the
        // first input, the untouched picture.
        let weight = if mixed && !matches!(e.kind, EffectKind::Shake | EffectKind::ZoomPunch) {
            sv
        } else {
            1.0
        };
        let mix = if faded && e.kind != EffectKind::Shake {
            let k = format!("{weight}*{}", fade("T"));
            format!("blend=all_expr='B*{k}+A*(1-{k})'")
        } else if weight < 1.0 {
            format!("blend=all_mode=normal:all_opacity={}", round3(1.0 - weight))
        } else {
            "overlay=0:0".to_string()
        };
        parts.push(format!("[ea{j}][ef{j}]{mix}:{on}[vx{j}]"));
        v = format!("vx{j}");
    }
    if quality == Quality::Preview {
        chain.push(format!("scale=-2:{},fps={}", PREVIEW_HEIGHT, PREVIEW_FPS));
    }
    chain.push("format=yuv420p".to_string());
    parts.push(format!("[{v}]{}[vout]", chain.join(",")));

    // Audio: every layer padded to the full length, music ducked under the rest.
    let (mut plain, mut ducked) = (vec![a], Vec::new());
    for (j, layer) in t.audio.iter().enumerate() {
        let label = format!("l{}", j);
        audio_layer(&mut parts, layer, audio_inputs[j], &total, &label);
        if layer.duck {
            ducked.push(label)
        } else {
            plain.push(label)
        }
    }
    let foreground = mix(&mut parts, &plain, "fg");
    let mixed = if ducked.is_empty() {
        foreground
    } else {
        let music = mix(&mut parts, &ducked, "music");
        parts.push(format!("[{foreground}]asplit=2[fgmix][key]"));
        parts.push(format!(
            "[{music}][key]sidechaincompress=threshold=0.03:ratio=6:attack=20:release=300[ducked]"
        ));
        parts.push("[fgmix][ducked]amix=inputs=2:duration=first:normalize=0[mixed]".to_string());
        "mixed".to_string()
    };
    // normalize=0 keeps every layer at its own volume, so stop the sum clipping.
    parts.push(format!("[{mixed}]alimiter=limit=0.95:level=0[aout]"));

    parts.join(";")
}

/// `x` with at most 3 decimals, for filter arguments.
fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// Mix `labels` into one stream named `name`; a single label passes through.
fn mix(parts: &mut Vec<String>, labels: &[String], name: &str) -> String {
    if labels.len() == 1 {
        return labels[0].clone();
    }
    let inputs: String = labels.iter().map(|l| format!("[{}]", l)).collect();
    parts.push(format!(
        "{inputs}amix=inputs={}:duration=first:normalize=0[{name}]",
        labels.len()
    ));
    name.to_string()
}

/// One audio layer as `[label]`: its source, volume and fades, preceded by
/// silence up to its start and padded to the timeline's length.
///
/// The silence is concatenated rather than added with `adelay`: in ffmpeg 6.1
/// `adelay` right after a generated source (`aevalsrc`, `sine`) let the sound
/// through undelayed.
fn audio_layer(
    parts: &mut Vec<String>,
    layer: &AudioLayer,
    input: Option<usize>,
    total: &str,
    label: &str,
) {
    let len = layer.length.as_secs_f64();
    let source = match (&layer.input, input) {
        (AudioInput::File { .. }, Some(k)) => format!("[{}:a]{}", k, AUDIO_FORMAT),
        (AudioInput::Sfx(sfx), _) => {
            let period = layer.beats.map_or(0.5, |b| b.1);
            format!("{},{}", sfx_source(*sfx, len, period), AUDIO_FORMAT)
        }
        (AudioInput::File { .. }, None) => unreachable!("file layers always have an input"),
    };
    let mut chain = format!(
        "{},atrim=duration={:.3},volume={}",
        source, len, layer.volume
    );
    if !layer.fade_in.is_zero() {
        write!(chain, ",afade=t=in:d={}", format_seconds(layer.fade_in)).unwrap();
    }
    if !layer.fade_out.is_zero() {
        write!(
            chain,
            ",afade=t=out:st={}:d={}",
            format_seconds(layer.length - layer.fade_out),
            format_seconds(layer.fade_out)
        )
        .unwrap();
    }
    let pad = format!("apad,atrim=duration={}[{}]", total, label);
    if layer.at.is_zero() {
        parts.push(format!("{},{}", chain, pad));
    } else {
        parts.push(format!("{}[{}body]", chain, label));
        parts.push(format!(
            "anullsrc=r=48000:cl=stereo:d={},{}[{}lead]",
            format_seconds(layer.at),
            AUDIO_FORMAT,
            label
        ));
        parts.push(format!(
            "[{label}lead][{label}body]concat=n=2:v=0:a=1,{pad}"
        ));
    }
}

/// A built-in sound effect, synthesised so no audio files ship with the tool.
/// `period` is the seconds between beats of `beat`.
pub fn sfx_source(sfx: Sfx, len: f64, period: f64) -> String {
    match sfx {
        Sfx::SwooshReverse => format!(
            "anoisesrc=d={len:.3}:c=pink:r=48000:a=1,highpass=f=400,lowpass=f=6000,volume=3,afade=t=in:d={:.3}:curve=exp,afade=t=out:st={:.3}:d={:.3}",
            len * 0.85,
            len * 0.85,
            len * 0.15
        ),
        Sfx::Glitch => format!(
            "aevalsrc=exprs='0.4*sgn(sin(2*PI*(300+900*mod(floor(t*30),3))*t))*lt(mod(t,0.05),0.035)':s=48000:d={len:.3}"
        ),
        Sfx::Pop => format!(
            "aevalsrc=exprs='0.8*sin(2*PI*(300+900*exp(-40*t))*t)*exp(-25*t)':s=48000:d={len:.3}"
        ),
        // Key clicks about 12 a second, some louder than others.
        Sfx::Typing => format!(
            "aevalsrc=exprs='0.7*(random(0)*2-1)*exp(-400*mod(t,0.085))*(0.5+0.5*pow(sin(7*t),2))':s=48000:d={len:.3},highpass=f=1500"
        ),
        // Kick on every beat, hi-hat between.
        Sfx::Beat => format!(
            "aevalsrc=exprs='0.9*sin(2*PI*(45+90*exp(-25*mod(t,{period:.4})))*mod(t,{period:.4}))*exp(-12*mod(t,{period:.4}))+0.12*(random(0)*2-1)*exp(-50*mod(t+{:.4},{period:.4}))':s=48000:d={len:.3}",
            period / 2.0
        ),
        Sfx::Whoosh => format!(
            "anoisesrc=d={len:.3}:c=pink:r=48000:a=1,highpass=f=400,lowpass=f=6000,volume=3,afade=t=in:d={:.3}:curve=exp,afade=t=out:st={:.3}:d={:.3}",
            len * 0.6,
            len * 0.6,
            len * 0.4
        ),
        Sfx::Hit => format!(
            "aevalsrc=exprs='0.9*sin(2*PI*55*t)*exp(-5*t)+0.4*(random(0)*2-1)*exp(-25*t)':s=48000:d={len:.3}"
        ),
        Sfx::Boom => format!(
            "aevalsrc=exprs='0.9*sin(2*PI*(38+30*exp(-3*t))*t)*exp(-1.8*t)':s=48000:d={len:.3}"
        ),
        Sfx::Riser | Sfx::RiseShort => format!(
            "aevalsrc=exprs='(0.5*sin(2*PI*(150*t+500*t*t/{len:.3}))+0.25*(random(0)*2-1))*pow(t/{len:.3},2)':s=48000:d={len:.3}"
        ),
        Sfx::Click => {
            format!("aevalsrc=exprs='0.8*sin(2*PI*1800*t)*exp(-150*t)':s=48000:d={len:.3}")
        }
    }
}

/// `p`, the progress of a move starting at `start` lasting `over` seconds,
/// clamped to 0..1.
fn progress(start: f64, over: f64) -> String {
    if over <= 0.0 {
        format!("gte(t,{start:.3})")
    } else {
        format!("clip((t-{start:.3})/{over:.3},0,1)")
    }
}

/// Apply `ease` to the progress expression `p`.
fn ease(ease: Ease, p: &str) -> String {
    match ease {
        Ease::Linear => p.to_string(),
        // smootherstep: 6p^5 - 15p^4 + 10p^3
        Ease::Smooth => format!("(pow({p},3)*({p}*(6*{p}-15)+10))"),
        // ease-out cubic: 1 - (1-p)^3
        Ease::Snap => format!("(1-pow(1-{p},3))"),
    }
}

/// The zoom of a clip as per-frame `scale` + `crop`.
///
/// Each keyframe adds its change in scale (and center) times its eased
/// progress, so the expression is a sum rather than nested ifs. `crop` sizes
/// are evaluated once, so the zoom is a per-frame scale cropped back to a fixed
/// size, and the crop offset is computed from the zoom itself: after a
/// per-frame scale, `crop` still sees the first frame's `iw`.
pub fn zoom_filter(keys: &[ZoomKey], w: u32, h: u32) -> String {
    if keys.is_empty() {
        return String::new();
    }
    let (mut z, mut cx, mut cy) = ("1".to_string(), "0.5".to_string(), "0.5".to_string());
    let (mut scale, mut center) = (1.0, (0.5, 0.5));
    for k in keys {
        let e = ease(k.ease, &progress(k.at.as_secs_f64(), k.over.as_secs_f64()));
        if k.scale != scale {
            write!(z, "+{:.4}*{}", k.scale - scale, e).unwrap();
            scale = k.scale;
        }
        if let Some((x, y)) = k.center {
            if x != center.0 {
                write!(cx, "+{:.4}*{}", x - center.0, e).unwrap();
            }
            if y != center.1 {
                write!(cy, "+{:.4}*{}", y - center.1, e).unwrap();
            }
            center = (x, y);
        }
    }
    let sw = format!("trunc({w}*({z})/2)*2");
    let sh = format!("trunc({h}*({z})/2)*2");
    format!(
        ",scale=w='{sw}':h='{sh}':eval=frame,crop={w}:{h}:'clip(({cx})*{sw}-{w}/2,0,{sw}-{w})':'clip(({cy})*{sh}-{h}/2,0,{sh}-{h})'"
    )
}

// ---------------------------------------------------------------------------
// Text: an ASS document drawn by libass
// ---------------------------------------------------------------------------

struct Style {
    size: f64,
    bold: bool,
    align: u8,
    /// BorderStyle 3 draws an opaque box in the outline color.
    boxed: bool,
    outline: f64,
    shadow: f64,
    spacing: f64,
    margin_x: f64,
    margin_y: f64,
    accent: AssColor,
}

const WHITE: AssColor = AssColor {
    r: 255,
    g: 255,
    b: 255,
    alpha: 0,
};
const ACCENT: AssColor = AssColor {
    r: 0xD9,
    g: 0x77,
    b: 0x57,
    alpha: 0,
};
const DARK_BOX: AssColor = AssColor {
    r: 0,
    g: 0,
    b: 0,
    alpha: 0x60,
};

/// Sizes are fractions of the frame height (margins of width for x), so a
/// preset looks the same at any resolution.
fn style(preset: Preset) -> Style {
    let base = Style {
        size: 0.085,
        bold: true,
        align: preset.align(),
        boxed: false,
        outline: 0.0,
        shadow: 0.004,
        spacing: 0.0,
        margin_x: 0.06,
        margin_y: preset.margin_y(),
        accent: ACCENT,
    };
    match preset {
        Preset::Hero => Style {
            size: 0.13,
            shadow: 0.006,
            ..base
        },
        Preset::Title => base,
        Preset::Subtitle => Style {
            size: 0.05,
            bold: false,
            shadow: 0.003,
            ..base
        },
        Preset::LowerThird => Style {
            size: 0.045,
            boxed: true,
            outline: 0.015,
            shadow: 0.0,
            ..base
        },
        Preset::Caption => Style {
            size: 0.04,
            bold: false,
            boxed: true,
            outline: 0.012,
            shadow: 0.0,
            accent: DARK_BOX,
            ..base
        },
        Preset::Kicker => Style {
            size: 0.032,
            shadow: 0.002,
            spacing: 0.006,
            ..base
        },
        // Sized by their lines' tags; the style sets the big line.
        Preset::Split | Preset::Stat => Style {
            size: 0.13,
            shadow: 0.006,
            ..base
        },
        Preset::Badge => Style {
            size: 0.028,
            boxed: true,
            outline: 0.008,
            shadow: 0.0,
            spacing: 0.004,
            ..base
        },
    }
}

fn ass_color(c: AssColor) -> String {
    format!("&H{:02X}{:02X}{:02X}{:02X}", c.alpha, c.b, c.g, c.r)
}

fn ass_time(d: Duration) -> String {
    let cs = d.as_millis() / 10;
    format!(
        "{}:{:02}:{:02}.{:02}",
        cs / 360_000,
        cs / 6000 % 60,
        cs / 100 % 60,
        cs % 100
    )
}

/// Rate the cursor's path is sampled and drawn at.
const CURSOR_RATE: f64 = 30.0;
/// Samples on each side averaged into one drawn position: about ±0.1s.
const CURSOR_SMOOTH: usize = 3;
/// `cursor: "hide-idle"` fades a pointer out after it rests this long.
const CURSOR_IDLE: f64 = 1.5;
const CURSOR_FADE: f64 = 0.25;
/// A classic arrow, its tip at (0, 0), 20 units tall.
const ARROW: &str = "m 0 0 l 0 17 l 4 13 l 7 20 l 10 19 l 7 12 l 12 12";
/// How long a click's ripple grows and fades.
const RIPPLE: f64 = 0.45;

/// The ASS document that redraws a clip's logged pointer on its source
/// frames: a larger, smoothed arrow and a ripple on each click. Drawn before
/// the clip is scaled, framed and zoomed, so it follows all of that. `None`
/// when the clip has no log to draw.
pub fn build_cursor_ass(clip: &Clip) -> Option<String> {
    let p = clip.pointer.as_ref().filter(|p| p.cursor != Cursor::None)?;
    let ClipInput::Video {
        start,
        size: Some((w, h)),
        ..
    } = &clip.input
    else {
        return None;
    };
    let (w, h) = (*w as f64, *h as f64);
    let log = &p.log;
    // Log times and positions to clip-relative source seconds and pixels.
    let begin = start.as_secs_f64() - p.offset;
    let place = |e: &[f64; 3]| {
        (
            e[0] - begin,
            e[1] / log.screen[0].max(1.0) * w,
            e[2] / log.screen[1].max(1.0) * h,
        )
    };
    let moves: Vec<_> = log.moves.iter().map(place).collect();
    let clicks: Vec<_> = log.clicks.iter().map(place).collect();
    let first = moves.first()?;
    let span = source_time(&clip.speed, clip.length.as_secs_f64());
    let n = (span * CURSOR_RATE).ceil() as usize;

    // Where the pointer was at each sample, held from the last move, and
    // when it last moved or clicked (at the latest, when the log began).
    let (mut held, mut rested) = (Vec::with_capacity(n + 1), Vec::with_capacity(n + 1));
    let (mut m, mut c, mut pos, mut active) = (0, 0, (first.1, first.2), -begin);
    for k in 0..=n {
        let t = k as f64 / CURSOR_RATE;
        while m < moves.len() && moves[m].0 <= t {
            (pos, active) = ((moves[m].1, moves[m].2), active.max(moves[m].0));
            m += 1;
        }
        while c < clicks.len() && clicks[c].0 <= t {
            active = active.max(clicks[c].0);
            c += 1;
        }
        held.push(pos);
        rested.push(t - active);
    }
    let smooth: Vec<(f64, f64)> = (0..=n)
        .map(|k| {
            let window = &held[k.saturating_sub(CURSOR_SMOOTH)..=(k + CURSOR_SMOOTH).min(n)];
            let count = window.len() as f64;
            (
                window.iter().map(|p| p.0).sum::<f64>() / count,
                window.iter().map(|p| p.1).sum::<f64>() / count,
            )
        })
        .collect();

    let scale = h * 0.032 / 20.0 * 100.0;
    let border = (h / 1080.0 * 1.6).max(1.0);
    let mut doc = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {h}\nScaledBorderAndShadow: yes\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Cursor,Sans,20,&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,{border:.1},0,7,0,0,0,1\n\n[Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    );
    let time = |t: f64| ass_time(Duration::from_secs_f64(t.max(0.0)));
    // A pointer on another display (macOS logs global points) is not drawn.
    let on_screen = |x: f64, y: f64| (0.0..=w).contains(&x) && (0.0..=h).contains(&y);
    for &(t, x, y) in clicks
        .iter()
        .filter(|c| (0.0..span).contains(&c.0) && on_screen(c.1, c.2))
    {
        let r = h * 0.03;
        writeln!(
            doc,
            "Dialogue: 0,{},{},Cursor,,0,0,0,,{{\\an5\\pos({x:.1},{y:.1})\\bord{border:.1}\\1a&HB0&\\3a&H30&\\fscx30\\fscy30\\t(0,{},\\fscx100\\fscy100\\1a&HFF&\\3a&HFF&)\\p1}}{}{{\\p0}}",
            time(t),
            time(t + RIPPLE),
            (RIPPLE * 1000.0) as u32,
            circle(r)
        )
        .unwrap();
    }
    // One event per sample, merged while the pointer rests.
    /// Start, end, from, to and alpha of one drawn arrow.
    type Arrow = (f64, f64, (f64, f64), (f64, f64), u8);
    let mut pending: Option<Arrow> = None;
    let flush = |e: Arrow, doc: &mut String| {
        let (t0, t1, a, b, alpha) = e;
        let place = if a == b {
            format!("\\pos({:.1},{:.1})", a.0, a.1)
        } else {
            format!("\\move({:.1},{:.1},{:.1},{:.1})", a.0, a.1, b.0, b.1)
        };
        writeln!(
            doc,
            "Dialogue: 1,{},{},Cursor,,0,0,0,,{{\\an7{place}\\alpha&H{alpha:02X}&\\fscx{scale:.0}\\fscy{scale:.0}\\p1}}{ARROW}{{\\p0}}",
            time(t0),
            time(t1)
        )
        .unwrap();
    };
    for k in 0..n {
        let (t0, t1) = (
            k as f64 / CURSOR_RATE,
            ((k + 1) as f64 / CURSOR_RATE).min(span),
        );
        let shown = match p.cursor {
            Cursor::HideIdle => 1.0 - ((rested[k] - CURSOR_IDLE) / CURSOR_FADE).clamp(0.0, 1.0),
            _ => 1.0,
        };
        let (a, b) = (smooth[k], smooth[k + 1]);
        let shown = if on_screen(a.0, a.1) { shown } else { 0.0 };
        let alpha = ((1.0 - shown) * 255.0).round() as u8;
        match &mut pending {
            Some(e) if a == b && e.2 == e.3 && e.3 == a && e.4 == alpha => e.1 = t1,
            _ => {
                if let Some(e) = pending.take() {
                    flush(e, &mut doc);
                }
                pending = (alpha < 255).then_some((t0, t1, a, b, alpha));
            }
        }
    }
    if let Some(e) = pending {
        flush(e, &mut doc);
    }
    Some(doc)
}

/// An ASS drawing of a circle of radius `r`, from four Bézier quarters.
/// libass places a drawing by its size from (0, 0), so it spans 0 to 2r.
fn circle(r: f64) -> String {
    let k = r * 0.5523;
    let points = [
        (k, -r, r, -k, r, 0.0),
        (r, k, k, r, 0.0, r),
        (-k, r, -r, k, -r, 0.0),
        (-r, -k, -k, -r, 0.0, -r),
    ];
    let mut path = format!("m {r:.1} 0");
    for q in points {
        let [a, b, c, d, e, f] = [q.0, q.1, q.2, q.3, q.4, q.5].map(|v| v + r);
        write!(path, " b {a:.1} {b:.1} {c:.1} {d:.1} {e:.1} {f:.1}").unwrap();
    }
    path
}

/// Escape text for an ASS event: braces would open an override block, and a
/// backslash before N, n, or h would become a line break or hard space.
pub fn escape_ass_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            // A word joiner after the backslash keeps it literal and invisible.
            '\\' => out.push_str("\\\u{2060}"),
            '\n' => out.push_str("\\N"),
            _ => out.push(ch),
        }
    }
    out
}

/// The ASS document for every text item on the timeline.
pub fn build_ass(t: &Timeline) -> String {
    let (w, h) = (t.width as f64, t.height as f64);
    let mut doc = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {}\nPlayResY: {}\nWrapStyle: 0\nScaledBorderAndShadow: yes\nKerning: yes\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n",
        t.width, t.height
    );
    for (name, preset) in crate::timeline::PRESETS {
        let s = style(*preset);
        writeln!(
            doc,
            "Style: {},{},{:.0},{},{},{},&H60000000,{},0,0,0,100,100,{:.1},0,{},{:.1},{:.1},{},{:.0},{:.0},{:.0},1",
            name,
            t.font,
            s.size * h,
            ass_color(WHITE),
            ass_color(WHITE),
            ass_color(s.accent),
            if s.bold { -1 } else { 0 },
            s.spacing * h,
            if s.boxed { 3 } else { 1 },
            s.outline * h,
            s.shadow * h,
            s.align,
            s.margin_x * w,
            s.margin_x * w,
            s.margin_y * h
        )
        .unwrap();
    }
    doc.push_str("\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    for text in &t.texts {
        for (start, end, layer, body) in text_events(text, t) {
            let name = crate::timeline::PRESETS
                .iter()
                .find(|(_, p)| *p == text.preset)
                .unwrap()
                .0;
            writeln!(
                doc,
                "Dialogue: {},{},{},{},,0,0,0,,{}",
                layer,
                ass_time(start),
                ass_time(end),
                name,
                body
            )
            .unwrap();
        }
    }
    doc
}

/// Tags that size the two lines of a `split` or `stat` text, one per line.
fn line_tags(preset: Preset, h: f64) -> Vec<String> {
    let size = |p: Preset| style(p).size * h;
    match preset {
        Preset::Split => vec![
            format!(
                "\\fs{:.0}\\fsp{:.1}",
                size(Preset::Kicker),
                style(Preset::Kicker).spacing * h
            ),
            format!("\\fs{:.0}\\fsp0", size(Preset::Hero)),
        ],
        Preset::Stat => vec![
            String::new(),
            format!("\\fs{:.0}\\b0", size(Preset::Subtitle)),
        ],
        _ => vec![],
    }
}

/// The text's characters, each marked when it sits between `**` (only
/// with a highlight color: otherwise `**` is literal).
fn segments(text: &str, highlight: bool) -> Vec<(char, bool)> {
    if !highlight {
        return text.chars().map(|c| (c, false)).collect();
    }
    text.split("**")
        .enumerate()
        .flat_map(|(i, part)| part.chars().map(move |c| (c, i % 2 == 1)))
        .collect()
}

/// `chars[from..to]` as ASS text: highlighted runs in `hl`, the rest in
/// `base`, and each line opened with its `line_tags`.
fn render(
    chars: &[(char, bool)],
    from: usize,
    to: usize,
    base: &str,
    hl: Option<&str>,
    line_tags: &[String],
) -> String {
    let mut out = String::new();
    let mut line = chars[..from].iter().filter(|c| c.0 == '\n').count();
    let open = |out: &mut String, line: usize| {
        if let Some(t) = line_tags.get(line).filter(|t| !t.is_empty()) {
            write!(out, "{{{}}}", t).unwrap();
        }
    };
    if from == 0 {
        open(&mut out, 0);
    }
    // The color the previous part left on.
    let mut lit = chars[..from]
        .iter()
        .rev()
        .find(|c| c.0 != '\n')
        .is_some_and(|c| c.1);
    for &(c, on) in &chars[from..to] {
        if c == '\n' {
            out.push_str("\\N");
            line += 1;
            open(&mut out, line);
            continue;
        }
        if let Some(hl) = hl
            && on != lit
        {
            write!(out, "{{\\1c{}}}", if on { hl } else { base }).unwrap();
            lit = on;
        }
        out.push_str(&escape_ass_text(&c.to_string()));
    }
    out
}

/// How far a top or bottom text moves to clear a bar on its edge while
/// both are on screen.
fn bar_shift(text: &Text, align: u8, margin: f64, bars: &[Bar], h: f64) -> f64 {
    let (edge, sign) = match (align - 1) / 3 {
        0 => (BarPosition::Bottom, -1.0),
        2 => (BarPosition::Top, 1.0),
        _ => return 0.0,
    };
    let end = text.start + text.length;
    let Some(bar) = bars
        .iter()
        .filter(|b| b.position == edge && b.start < end && text.start < b.start + b.length)
        .map(|b| b.height)
        .max()
    else {
        return 0.0;
    };
    let need = bar as f64 + 0.02 * h;
    if need <= margin {
        0.0
    } else {
        sign * (need - margin)
    }
}

/// What one ASS event draws: the text, its blurred shadow, or a vector
/// shape (a rounded box or a marker stroke) placed by its top-left corner.
enum Kind<'a> {
    Text,
    Shadow(&'a TextShadow),
    Shape {
        body: String,
        color: AssColor,
        /// Grows from the left, like a marker stroke.
        sweep: bool,
    },
}

/// How far a text moves from its anchor: its `offset`, out of the bars on
/// its edge, or into the middle of its bar for `bar-top`/`bar-bottom`.
fn text_shift(text: &Text, t: &Timeline, s: &Style, align: u8) -> (f64, f64) {
    let (w, h) = (t.width as f64, t.height as f64);
    let dx = text.offset.0 * w;
    let mut dy = text.offset.1 * h + bar_shift(text, align, s.margin_y * h, &t.bars, h);
    // `bar-top`/`bar-bottom`: centered in the tallest such bar it is in.
    if let Some(edge) = text.bar {
        let bar = t
            .bars
            .iter()
            .filter(|b| {
                b.position == edge
                    && b.start <= text.start
                    && text.start + text.length <= b.start + b.length
            })
            .map(|b| b.height as f64)
            .fold(0.0, f64::max);
        dy += match edge {
            BarPosition::Top => bar / 2.0 - h / 2.0,
            _ => h / 2.0 - bar / 2.0,
        };
    }
    (dx, dy)
}

/// The area a text covers in pixels, `[left, top, right, bottom]`, and
/// whether its width was measured in a `fonts` file rather than guessed.
/// shortcut: lines are 1.2 sizes apart unless `line_height` says, and an
/// unmeasured letter is 0.55 sizes wide, as in most fonts; read the font's
/// line gap and the installed font's widths if a warning misfires.
pub fn text_box(text: &Text, t: &Timeline) -> ([f64; 4], bool) {
    let (w, h) = (t.width as f64, t.height as f64);
    let s = style(text.preset);
    let align = text.align.unwrap_or(s.align);
    let size = text.size.map_or(s.size * h, f64::from);
    let (dx, dy) = text_shift(text, t, &s, align);
    let (ax, ay) = anchor(&s, align, w, h);
    let (ax, ay) = (ax + dx, ay + dy);
    let highlight = text.highlight.is_some() || text.marker.is_some();
    let lines: Vec<String> = segments(&text.text, highlight)
        .split(|c| c.0 == '\n')
        .map(|l| l.iter().map(|c| c.0).collect())
        .collect();
    let block = lines.len() as f64 * text.line_height.unwrap_or(1.2) * size;
    let top = match (align - 1) / 3 {
        0 => ay - block,
        1 => ay - block / 2.0,
        _ => ay,
    };
    let weight = text.weight.unwrap_or(if s.bold { 700 } else { 400 });
    let face = crate::font::face(&t.faces, text.font.as_deref().unwrap_or(&t.font), weight);
    let spacing = text.letter_spacing.map_or(s.spacing * h, |ls| ls * size);
    let width = lines
        .iter()
        .map(|l| match face {
            Some(f) => f.width(l, size, spacing),
            None => l.chars().count() as f64 * (0.55 * size + spacing),
        })
        .fold(0.0, f64::max);
    let left = ax - ((align - 1) % 3) as f64 / 2.0 * width;
    ([left, top, left + width, top + block], face.is_some())
}

/// Whether a text gets its own backing that keeps it readable on any
/// footage: its preset's box, or an outline or shadow it was given.
pub fn text_backed(text: &Text) -> bool {
    style(text.preset).boxed || text.stroke.is_some() || text.shadow.is_some()
}

/// Where libass anchors a text of `align` with the style's margins.
fn anchor(s: &Style, align: u8, w: f64, h: f64) -> (f64, f64) {
    let x = match align % 3 {
        1 => s.margin_x * w,
        2 => w / 2.0,
        _ => w - s.margin_x * w,
    };
    let y = match (align - 1) / 3 {
        0 => h - s.margin_y * h,
        1 => h / 2.0,
        _ => s.margin_y * h,
    };
    (x, y)
}

/// A `w` by `h` rectangle with corners of radius `r`, as an ASS drawing.
fn rounded_rect(w: f64, h: f64, r: f64) -> String {
    let k = r * 0.448; // r - r·0.552: the Bézier handle of a quarter circle.
    format!(
        "m {r:.1} 0 l {:.1} 0 b {:.1} 0 {w:.1} {k:.1} {w:.1} {r:.1} l {w:.1} {:.1} b {w:.1} {:.1} {:.1} {h:.1} {:.1} {h:.1} \
         l {r:.1} {h:.1} b {k:.1} {h:.1} 0 {:.1} 0 {:.1} l 0 {r:.1} b 0 {k:.1} {k:.1} 0 {r:.1} 0",
        w - r,
        w - k,
        h - r,
        h - k,
        w - k,
        w - r,
        h - k,
        h - r
    )
}

/// One text item as ASS events `(start, end, layer, body)`. Most are a
/// single event; a typewriter or counter is one event per step, an exit
/// other than a fade is an event of its own, lines spaced by `line_height`
/// are drawn one per event (libass has no line spacing) entering in turn,
/// chars-up draws each letter as its own event, and a shadow is a blurred
/// copy on the layer below. A rounded box and marker strokes are shapes on
/// that lower layer, sized by measuring the text in its font file.
fn text_events(text: &Text, t: &Timeline) -> Vec<(Duration, Duration, u8, String)> {
    let (w, h) = (t.width as f64, t.height as f64);
    let s = style(text.preset);
    // A marker on a boxed preset needs the box as a shape: the style's box
    // is part of the text and would cover it.
    let text = &Text {
        radius: text
            .radius
            .or((text.marker.is_some() && s.boxed).then_some(0.0)),
        ..text.clone()
    };
    let align = text.align.unwrap_or(s.align);
    let size = text.size.map_or(s.size * h, f64::from);
    let (dx, dy) = text_shift(text, t, &s, align);
    let chars = segments(
        &text.text,
        text.highlight.is_some() || text.marker.is_some(),
    );
    let weight = text.weight.unwrap_or(if s.bold { 700 } else { 400 });
    let face = crate::font::face(&t.faces, text.font.as_deref().unwrap_or(&t.font), weight);
    let spacing = text.letter_spacing.map_or(s.spacing * h, |ls| ls * size);
    let measure = |l: &[(char, bool)]| -> f64 {
        let l: String = l.iter().map(|c| c.0).collect();
        face.map_or(0.0, |f| f.width(&l, size, spacing))
    };
    let row = (align - 1) / 3;
    // 0 for a left anchor, 0.5 centered, 1 right.
    let col = ((align - 1) % 3) as f64 / 2.0;
    let (ax, ay) = anchor(&s, align, w, h);
    let (ax, ay) = (ax + dx, ay + dy);

    let mut groups = vec![(chars.clone(), 0.0)];
    let spaced = text
        .line_height
        .or((text.animate == Animate::CharsUp).then_some(1.0));
    if let Some(lh) = spaced {
        let lines: Vec<Vec<(char, bool)>> =
            chars.split(|c| c.0 == '\n').map(|l| l.to_vec()).collect();
        let n = lines.len() as f64;
        let step = lh * size;
        groups = lines
            .into_iter()
            .enumerate()
            .map(|(k, l)| {
                let k = k as f64;
                let y = match row {
                    0 => -(n - 1.0 - k) * step,
                    1 => (k - (n - 1.0) / 2.0) * step,
                    _ => k * step,
                };
                (l, y)
            })
            .collect();
    }

    // The ticker moves everything from just off the right edge to just off
    // the left one, all lines by the same distance.
    let widest = chars
        .split(|c| c.0 == '\n')
        .map(measure)
        .fold(0.0, f64::max);
    let from = ax - col * widest;
    let ticker = (text.animate == Animate::Ticker).then_some((w - from, -widest - from));
    // Spaced lines enter one after another and leave together.
    let stagger = match ticker {
        Some(_) => Duration::ZERO,
        None => (text.length / 4 / groups.len() as u32).min(Duration::from_millis(150)),
    };
    let mut out = Vec::new();
    for (k, (chars, y)) in groups.into_iter().enumerate() {
        let line = Text {
            start: text.start + stagger * k as u32,
            length: text.length - stagger * k as u32,
            ..text.clone()
        };
        let lines: Vec<&[(char, bool)]> = chars.split(|c| c.0 == '\n').collect();
        let n = lines.len() as f64;
        let bw = lines.iter().map(|l| measure(l)).fold(0.0, f64::max);
        let top = ay + y - [n * size, n * size / 2.0, 0.0][row as usize];
        let left = |lw: f64| ax - col * lw;

        let mut shapes = Vec::new();
        if let Some(r) = text.radius {
            let pad = s.outline * h;
            let (x, y) = (left(bw) - pad, top - pad);
            let (bw, bh) = (bw + 2.0 * pad, n * size + 2.0 * pad);
            let color = text.accent.unwrap_or(s.accent);
            // Anchored like the text, so both scale about the same point.
            let at = (x + col * bw, y + [1.0, 0.5, 0.0][row as usize] * bh);
            let body = rounded_rect(bw, bh, r.min(bh.min(bw) / 2.0));
            shapes.push((body, color, align, at, false));
        }
        if let Some(color) = text.marker {
            for (i, l) in lines.iter().enumerate() {
                let x = left(measure(l));
                let mut from = 0;
                while let Some(a) = (from..l.len()).find(|&i| l[i].1) {
                    let b = (a..l.len()).find(|&i| !l[i].1).unwrap_or(l.len());
                    // Where letter `a` starts: the text through it, less its own width, so
                    // the kerning before it counts.
                    let x0 = measure(&l[..=a]) - measure(&l[a..=a]);
                    let x1 = measure(&l[..b]) - spacing;
                    let body = rounded_rect(x1 - x0 + 0.1 * size, 0.3 * size, 0.06 * size);
                    let at = (x + x0 - 0.05 * size, top + (i as f64 + 0.6) * size);
                    shapes.push((body, color, 7, at, true));
                    from = b;
                }
            }
        }
        for (body, color, align, at, sweep) in shapes {
            let kind = Kind::Shape { body, color, sweep };
            let (bx, by) = anchor(&s, align, w, h);
            let shift = (at.0 - bx, at.1 - by);
            for (a, b, body) in line_events(&line, t, align, size, shift, &kind, &[], ticker) {
                out.push((a, b, 0, body));
            }
        }

        // chars-up: each letter rises on its own, anchored left on its line.
        let pieces = if text.animate == Animate::CharsUp {
            let letters: Vec<usize> = (0..chars.len())
                .filter(|&i| !chars[i].0.is_whitespace())
                .collect::<Vec<_>>();
            let step =
                (line.length / 4 / letters.len().max(1) as u32).min(Duration::from_millis(40));
            let x = left(measure(&chars)) - anchor(&s, row * 3 + 1, w, h).0;
            letters
                .iter()
                .enumerate()
                .map(|(j, &i)| {
                    let shift = (x + measure(&chars[..=i]) - measure(&chars[i..=i]), dy + y);
                    let rise = Text {
                        start: line.start + step * j as u32,
                        length: line.length - step * j as u32,
                        animate: Animate::SlideUp,
                        ..line.clone()
                    };
                    (vec![chars[i]], row * 3 + 1, shift, rise)
                })
                .collect()
        } else {
            vec![(chars, align, (dx, dy + y), line)]
        };
        for (chars, align, (px, py), line) in pieces {
            if let Some(sh) = &text.shadow {
                let shift = (px + sh.offset.0, py + sh.offset.1);
                let kind = Kind::Shadow(sh);
                for (a, b, body) in line_events(&line, t, align, size, shift, &kind, &chars, ticker)
                {
                    out.push((a, b, 0, body));
                }
            }
            for (a, b, body) in
                line_events(&line, t, align, size, (px, py), &Kind::Text, &chars, ticker)
            {
                out.push((a, b, 1, body));
            }
        }
    }
    out
}

/// The tags that style the letters: color, accent, size, font, weight,
/// spacing, stroke, and the shadow copy's look.
fn text_tags(
    tags: &mut String,
    text: &Text,
    s: &Style,
    size: f64,
    h: f64,
    shadow: Option<&TextShadow>,
) {
    if let Some(c) = text.color {
        write!(
            *tags,
            "\\1c&H{:02X}{:02X}{:02X}&\\1a&H{:02X}&",
            c.b, c.g, c.r, c.alpha
        )
        .unwrap();
    }
    if let Some(a) = text.accent {
        write!(
            *tags,
            "\\3c&H{:02X}{:02X}{:02X}&\\3a&H{:02X}&",
            a.b, a.g, a.r, a.alpha
        )
        .unwrap();
        if !s.boxed {
            write!(*tags, "\\bord{:.1}", 0.004 * h).unwrap();
        }
    }
    if let Some(size) = text.size {
        write!(*tags, "\\fs{}", size).unwrap();
    }
    if let Some(f) = &text.font {
        write!(*tags, "\\fn{}", f).unwrap();
    }
    match text.weight {
        Some(400) => tags.push_str("\\b0"),
        Some(700) => tags.push_str("\\b1"),
        Some(n) => write!(*tags, "\\b{}", n).unwrap(),
        None => {}
    }
    if let Some(ls) = text.letter_spacing {
        write!(*tags, "\\fsp{:.1}", ls * size).unwrap();
    }
    if let Some((c, width)) = text.stroke {
        write!(
            *tags,
            "\\3c&H{:02X}{:02X}{:02X}&\\3a&H{:02X}&\\bord{:.1}",
            c.b, c.g, c.r, c.alpha, width
        )
        .unwrap();
    }
    if let Some(sh) = shadow {
        let c = sh.color;
        write!(
            *tags,
            "\\1c&H{:02X}{:02X}{:02X}&\\1a&H{:02X}&\\3a&HFF&\\4a&HFF&\\bord0\\shad0\\blur{:.1}",
            c.b, c.g, c.r, c.alpha, sh.blur
        )
        .unwrap();
    } else if text.shadow.is_some() {
        // The blurred copy replaces the style's hard shadow.
        tags.push_str("\\shad0");
    }
}

/// The events of `chars`, drawn at the anchor moved by `shift`, as the
/// text itself or, with `shadow`, as its blurred shadow.
#[allow(clippy::too_many_arguments)]
fn line_events(
    text: &Text,
    t: &Timeline,
    align: u8,
    size: f64,
    shift: (f64, f64),
    kind: &Kind,
    chars: &[(char, bool)],
    ticker: Option<(f64, f64)>,
) -> Vec<(Duration, Duration, String)> {
    let shadow = match kind {
        Kind::Shadow(sh) => Some(*sh),
        _ => None,
    };
    let (shape, sweep) = match kind {
        Kind::Shape { body, sweep, .. } => (Some(body), *sweep),
        _ => (None, false),
    };
    let exit = text.exit;
    // Shapes skip what only letters can do: color flashes, clipping to the
    // text, and (for a sweeping marker) scaling.
    let animate = match (shape.is_some(), text.animate) {
        (true, Animate::MaskReveal) => Animate::SlideUp,
        (true, Animate::Pop | Animate::ZoomOut) if sweep => Animate::Fade,
        (
            true,
            Animate::Typewriter
            | Animate::Words
            | Animate::Counter
            | Animate::CharsUp
            | Animate::Glitch,
        ) => Animate::Fade,
        (_, a) => a,
    };
    let (w, h) = (t.width as f64, t.height as f64);
    let s = style(text.preset);
    let len_ms = text.length.as_millis() as u64;
    let fade_out = (len_ms / 4).min(200);
    // An exit other than a fade plays as an event of its own at the end.
    let exit_ms = match exit {
        Exit::Fade | Exit::None => 0,
        _ => (len_ms / 4).min(300),
    };
    let out = if exit == Exit::Fade { fade_out } else { 0 };
    let base_color = shadow.map_or(text.color.unwrap_or(WHITE), |sh| sh.color);

    let mut tags = format!("\\an{}", align);
    if let Kind::Shape { color: c, .. } = kind {
        write!(
            tags,
            "\\1c&H{:02X}{:02X}{:02X}&\\1a&H{:02X}&\\bord0\\shad0\\p1",
            c.b, c.g, c.r, c.alpha
        )
        .unwrap();
    } else {
        text_tags(&mut tags, text, &s, size, h, shadow);
    }
    if shape.is_none() && text.radius.is_some() {
        // The rounded shape replaces the style's box.
        tags.push_str("\\3a&HFF&\\4a&HFF&");
    }
    // Where libass anchors the text for this alignment, for \move and \pos.
    let (ax, ay) = anchor(&s, align, w, h);
    let (ax, ay) = (ax + shift.0, ay + shift.1);
    let pos = if shift != (0.0, 0.0) {
        format!("\\pos({ax:.0},{ay:.0})")
    } else {
        String::new()
    };
    let base = format!(
        "&H{:02X}{:02X}{:02X}&",
        base_color.b, base_color.g, base_color.r
    );
    let hl = match (text.highlight, shadow) {
        (Some(c), None) => Some(format!("&H{:02X}{:02X}{:02X}&", c.b, c.g, c.r)),
        _ => None,
    };
    let lines = line_tags(text.preset, h);
    let draw = |chars: &[(char, bool)], from: usize, to: usize| match shape {
        Some(body) => body.clone(),
        None => render(chars, from, to, &base, hl.as_deref(), &lines),
    };

    let mut anim = match animate {
        Animate::None => String::new(),
        Animate::Fade => format!("\\fad(250,{out})"),
        Animate::Pop => format!(
            "\\fad(100,{out})\\fscx50\\fscy50\\t(0,220,\\fscx108\\fscy108)\\t(220,320,\\fscx100\\fscy100)"
        ),
        Animate::ZoomOut => {
            format!("\\fad(150,{out})\\fscx150\\fscy150\\t(0,450,0.5,\\fscx100\\fscy100)")
        }
        Animate::Focus => format!("\\fad(150,{out})\\blur18\\t(0,400,\\blur0)"),
        Animate::Glitch => format!(
            "\\fad(0,{out})\\t(0,70,\\fax0.35\\1c&HFFFF00&\\fscx110)\\t(70,140,\\fax-0.25\\1c&H0000FF&\\fscx95)\\t(140,210,\\fax0\\1c{base}\\fscx100)"
        ),
        Animate::SlideUp => format!(
            "\\fad(200,{out})\\move({ax:.0},{:.0},{ax:.0},{ay:.0},0,350)",
            ay + 0.05 * h
        ),
        Animate::SlideLeft => format!(
            "\\fad(200,{out})\\move({:.0},{ay:.0},{ax:.0},{ay:.0},0,350)",
            ax + 0.08 * w
        ),
        Animate::MaskReveal => {
            let block = (chars.iter().filter(|c| c.0 == '\n').count() + 1) as f64 * size * 1.25;
            let top = match (align - 1) / 3 {
                0 => ay - block,
                1 => ay - block / 2.0,
                _ => ay,
            };
            format!(
                "\\fad(0,{out})\\move({ax:.0},{:.0},{ax:.0},{ay:.0},0,450)\\clip(0,{:.0},{w:.0},{:.0})",
                ay + block,
                top - 0.1 * size,
                top + block + 0.1 * size
            )
        }
        Animate::Typewriter | Animate::Words | Animate::Counter | Animate::CharsUp => {
            format!("\\fad(0,{out})")
        }
        Animate::Ticker => {
            let (from, to) = ticker.unwrap_or_default();
            format!(
                "\\fad(0,{out})\\move({:.0},{ay:.0},{:.0},{ay:.0})",
                ax + from,
                ax + to
            )
        }
    };
    if sweep {
        anim.push_str("\\fscx0\\t(250,600,\\fscx100)");
    }
    let pos_for = |anim: &str| {
        if anim.contains("\\move") {
            ""
        } else {
            pos.as_str()
        }
    };

    let end = text.start + text.length - Duration::from_millis(exit_ms);
    let mut events: Vec<(Duration, Duration, String)> = match animate {
        Animate::Typewriter => {
            let step = crate::timeline::typing_step(text.length, chars.len());
            (1..=chars.len())
                .map(|n| {
                    let from = text.start + step * (n as u32 - 1);
                    let last = n == chars.len();
                    let to = if last { end } else { from + step };
                    // Only the last event fades out; earlier ones are replaced, not faded.
                    let anim = if last { anim.as_str() } else { "" };
                    let rest = if last {
                        String::new()
                    } else {
                        format!("{{\\alpha&HFF&}}{}", draw(chars, n, chars.len()))
                    };
                    (
                        from,
                        to,
                        format!("{{{}{}{}}}{}{}", tags, pos, anim, draw(chars, 0, n), rest),
                    )
                })
                .collect()
        }
        Animate::Words => {
            let starts: Vec<usize> = (0..chars.len())
                .filter(|&i| {
                    !chars[i].0.is_whitespace() && (i == 0 || chars[i - 1].0.is_whitespace())
                })
                .collect();
            let shown_ms = len_ms - exit_ms;
            let step = (shown_ms.saturating_sub(200) / starts.len().max(1) as u64).min(250);
            // Hide everything, then bring back each alpha as it was set:
            // fill, outline or box, and shadow.
            let restore = match shadow {
                Some(sh) => format!("\\1a&H{:02X}&", sh.color.alpha),
                // A rounded box hides the style's own box and shadow.
                None if text.radius.is_some() => {
                    format!("\\1a&H{:02X}&", text.color.map_or(0, |c| c.alpha))
                }
                None => format!(
                    "\\1a&H{:02X}&\\3a&H{:02X}&\\4a&H60&",
                    text.color.map_or(0, |c| c.alpha),
                    text.stroke
                        .map(|st| st.0)
                        .or(text.accent)
                        .unwrap_or(s.accent)
                        .alpha
                ),
            };
            let mut body = draw(chars, 0, starts.first().copied().unwrap_or(0));
            for (k, &from) in starts.iter().enumerate() {
                let to = starts.get(k + 1).copied().unwrap_or(chars.len());
                let t0 = k as u64 * step;
                write!(
                    body,
                    "{{\\alpha&HFF&\\t({},{},{})}}{}",
                    t0,
                    t0 + 200,
                    restore,
                    draw(chars, from, to)
                )
                .unwrap();
            }
            vec![(
                text.start,
                end,
                format!("{{{}{}{}}}{}", tags, pos, anim, body),
            )]
        }
        Animate::Counter => {
            let plain: String = chars.iter().map(|c| c.0).collect();
            let (at, digits, value, decimals) =
                crate::timeline::first_number(&plain).expect("validated: counters have a number");
            let fps = t.fps as f64;
            let frames = ((len_ms as f64 / 1000.0 * 0.6 * fps).round() as u32).max(1);
            let frame = Duration::from_secs_f64(1.0 / fps);
            (0..=frames)
                .map(|f| {
                    let p = f as f64 / frames as f64;
                    let v = value * (1.0 - (1.0 - p).powi(3));
                    let lit = chars[at].1;
                    let number: Vec<(char, bool)> = format!("{:.*}", decimals, v)
                        .chars()
                        .map(|c| (c, lit))
                        .collect();
                    let shown: Vec<(char, bool)> = chars[..at]
                        .iter()
                        .chain(&number)
                        .chain(&chars[at + digits..])
                        .copied()
                        .collect();
                    let from = text.start + frame * f;
                    let last = f == frames;
                    let to = if last { end } else { from + frame };
                    let anim = match (f, last) {
                        (0, _) => "\\fad(150,0)".to_string(),
                        (_, true) => anim.clone(),
                        _ => String::new(),
                    };
                    (
                        from,
                        to,
                        format!(
                            "{{{}{}{}}}{}",
                            tags,
                            pos,
                            anim,
                            draw(&shown, 0, shown.len())
                        ),
                    )
                })
                .collect()
        }
        _ => vec![(
            text.start,
            end,
            format!(
                "{{{}{}{}}}{}",
                tags,
                pos_for(&anim),
                anim,
                draw(chars, 0, chars.len())
            ),
        )],
    };

    if exit_ms > 0 {
        let d = exit_ms;
        let exit = match exit {
            Exit::SlideDown => format!(
                "\\fad(0,{d})\\move({ax:.0},{ay:.0},{ax:.0},{:.0},0,{d})",
                ay + 0.05 * h
            ),
            Exit::SlideLeft => format!(
                "\\fad(0,{d})\\move({ax:.0},{ay:.0},{:.0},{ay:.0},0,{d})",
                ax - 0.08 * w
            ),
            Exit::Pop => format!("\\fad(0,{d})\\t(0,{d},\\fscx60\\fscy60)"),
            _ => format!("\\fad(0,{d})\\t(0,{d},\\blur18)"),
        };
        events.push((
            end,
            text.start + text.length,
            format!(
                "{{{}{}{}}}{}",
                tags,
                pos_for(&exit),
                exit,
                draw(chars, 0, chars.len())
            ),
        ));
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{self, MediaInfo};

    fn timeline(json: &str) -> Timeline {
        let probe = |_: &Path| -> Result<MediaInfo, String> { Err("none".into()) };
        timeline::resolve(timeline::parse(json).unwrap(), Path::new("."), &probe).unwrap()
    }

    fn graph(t: &Timeline) -> String {
        let clips: Vec<_> = t.clips.iter().map(|_| None).collect();
        let audio: Vec<_> = t.audio.iter().map(|_| None).collect();
        build_render_filter(
            t,
            &clips,
            &audio,
            None,
            Some(Path::new("/tmp/t.ass")),
            Quality::Final,
        )
    }

    #[test]
    fn clips_join_with_xfade_at_the_overlap_and_concat_otherwise() {
        let g = graph(&timeline(
            r##"{"clips":[{"color":"#000000","length":2},{"color":"#111111","length":2,"transition":{"type":"wipeleft","length":0.5}},{"color":"#222222","length":1}]}"##,
        ));
        assert!(
            g.contains("[v0][v1]xfade=transition=wipeleft:duration=0.500:offset=1.500[vj1]"),
            "{}",
            g
        );
        assert!(g.contains("[a0][a1]acrossfade=d=0.500[aj1]"), "{}", g);
        assert!(
            g.contains("[vj1][aj1][v2][a2]concat=n=2:v=1:a=1[vj2][aj2]"),
            "{}",
            g
        );
    }

    #[test]
    fn ducked_music_is_compressed_by_everything_else() {
        let g = graph(&timeline(
            r##"{"clips":[{"color":"#000000","length":3}],"audio":[{"sfx":"whoosh","at":1},{"sfx":"riser","duck":true}]}"##,
        ));
        assert!(
            g.contains("[a0][l0]amix=inputs=2:duration=first:normalize=0[fg]"),
            "{}",
            g
        );
        assert!(g.contains("[l1][key]sidechaincompress"), "{}", g);
        assert!(g.contains("anullsrc=r=48000:cl=stereo:d=1.000"), "{}", g);
        assert!(g.contains("[l0lead][l0body]concat=n=2:v=0:a=1"), "{}", g);
        assert!(g.ends_with("alimiter=limit=0.95:level=0[aout]"), "{}", g);
    }

    /// A logged pointer becomes an arrow that follows it, a ripple on each
    /// click, an `ass` pass on the clip's source frames, and with hide-idle,
    /// an arrow that fades out once it rests.
    #[test]
    fn a_logged_pointer_is_redrawn_on_the_source_frames() {
        let mut t = timeline(r##"{"clips":[{"color":"#000000","length":4}]}"##);
        let c = &mut t.clips[0];
        c.input = ClipInput::Video {
            path: "demo.mp4".into(),
            start: Duration::from_secs(1),
            has_audio: false,
            size: Some((640, 360)),
        };
        c.pointer = Some(crate::timeline::Pointer {
            log: crate::input_log::InputLog {
                version: 1,
                screen: [1280.0, 720.0],
                moves: vec![
                    [0.5, 100.0, 100.0],
                    [1.5, 200.0, 100.0],
                    [2.0, 400.0, 300.0],
                ],
                clicks: vec![[2.2, 400.0, 300.0]],
                keys: vec![],
            },
            cursor: Cursor::HideIdle,
            offset: 0.0,
            ass: Some("cursor.ass".into()),
        });
        let doc = build_cursor_ass(&t.clips[0]).unwrap();
        // Positions are halved to the 640x360 source; times count from `start`.
        assert!(
            doc.contains(
                "Dialogue: 0,0:00:01.20,0:00:01.65,Cursor,,0,0,0,,{\\an5\\pos(200.0,150.0)"
            ),
            "{doc}"
        );
        assert!(doc.contains("\\move("), "{doc}");
        // Resting from 1.2s (the click), it fades from 2.7s and is gone after 2.95s.
        assert!(doc.contains("\\alpha&H00&"), "{doc}");
        let last = doc.lines().last().unwrap();
        assert!(last.starts_with("Dialogue: 1,0:00:02.9"), "{last}");
        let graph = build_render_filter(&t, &[Some(0)], &[], None, None, Quality::Final);
        assert!(
            graph.contains("[0:v]ass=filename=cursor.ass,scale="),
            "{graph}"
        );
    }

    /// `json`'s clips as videos with input 0, 1, … and the given frame size.
    fn video_graph(json: &str, size: (u32, u32)) -> String {
        let mut t = timeline(json);
        for c in &mut t.clips {
            c.input = ClipInput::Video {
                path: "demo.mp4".into(),
                start: Duration::ZERO,
                has_audio: false,
                size: Some(size),
            };
        }
        let clips: Vec<_> = (0..t.clips.len()).map(Some).collect();
        let audio: Vec<_> = t.audio.iter().map(|_| None).collect();
        build_render_filter(&t, &clips, &audio, None, None, Quality::Final)
    }

    #[test]
    fn without_frame_or_backdrop_a_video_is_letterboxed_as_before() {
        let g = video_graph(
            r##"{"clips":[{"color":"#000000","length":2}]}"##,
            (1280, 800),
        );
        assert!(
            g.starts_with("[0:v]scale=1920:1080:force_original_aspect_ratio=decrease,pad=1920:1080:(ow-iw)/2:(oh-ih)/2:color=black,fps=30,setsar=1"),
            "{}",
            g
        );
        assert!(!g.contains("bgs") && !g.contains("alphamerge"), "{}", g);
    }

    #[test]
    fn a_window_fits_the_footage_inside_the_padding_at_its_aspect() {
        let mut f = Frame {
            padding: 0.08,
            radius: 18,
            shadow_blur: 60,
            shadow_opacity: 0.5,
            shadow_offset: (0, 24),
            border: None,
            titlebar: None,
        };
        // 1080 - 2*86.4 = 907 high at 16:10 → 1450 wide.
        let w = window(&f, Some((1280, 800)), 1920, 1080);
        assert_eq!(
            w,
            Window {
                x: 235,
                y: 87,
                w: 1450,
                h: 906,
                bar: 0
            }
        );
        f.titlebar = Some(Titlebar::Macos);
        let w = window(&f, Some((1280, 800)), 1920, 1080);
        assert_eq!((w.h + w.bar, w.bar), (906, 34));
    }

    #[test]
    fn a_framed_clip_is_masked_and_laid_over_a_shadow_on_the_backdrop() {
        let mut t = timeline(
            r##"{"background":{"gradient":["#000000","#ff0000"],"angle":90},
                 "frame":{"radius":20,"titlebar":"plain"},
                 "clips":[{"color":"#000000","length":2},{"color":"#111111","length":2,"transition":{"type":"fade","length":0.5}}]}"##,
        );
        let frame = Frame {
            padding: 0.08,
            radius: 20,
            shadow_blur: 60,
            shadow_opacity: 0.5,
            shadow_offset: (0, 24),
            border: None,
            titlebar: Some(Titlebar::Plain),
        };
        for c in &mut t.clips {
            c.input = ClipInput::Video {
                path: "demo.mp4".into(),
                start: Duration::ZERO,
                has_audio: false,
                size: Some((1920, 1080)),
            };
            c.frame = Some(frame);
        }
        let g = build_render_filter(&t, &[Some(0), Some(1)], &[], None, None, Quality::Final);
        // One gradient, drawn once, split between the two clips, the second
        // cut from where it starts showing.
        assert!(
            g.contains("format=rgb24,geq=r='0+random(0)*2-1+255*clip("),
            "{}",
            g
        );
        assert!(
            g.contains(",trim=end_frame=1,loop=loop=-1:size=1,"),
            "{}",
            g
        );
        assert!(g.contains("split=2[bgs0][bgs1]"), "{}", g);
        assert!(
            g.contains("[bgs1]trim=start=1.500:duration=2.000,setpts=PTS-STARTPTS[bg1]"),
            "{}",
            g
        );
        assert!(g.contains(",pad=1552:906:0:34:color=0x2c2c30[w0]"), "{}", g);
        assert!(g.contains("[w0][m0]alphamerge[wa0]"), "{}", g);
        assert!(g.contains("gblur=sigma=30"), "{}", g);
        assert!(g.contains("[bs0][wa0]overlay=184:87[f0]"), "{}", g);
        assert!(g.contains("[f0]null,setsar=1,format=yuv420p"), "{}", g);
    }

    #[test]
    fn zoom_scales_per_frame_and_crops_from_the_zoom_not_iw() {
        let t = timeline(
            r##"{"clips":[{"color":"#000000","length":3,"zoom":[{"at":1,"scale":2,"center":[0.25,0.5],"over":0.5,"ease":"linear"}]}]}"##,
        );
        let f = zoom_filter(&t.clips[0].zoom, 1920, 1080);
        assert!(
            f.contains("scale=w='trunc(1920*(1+1.0000*clip((t-1.000)/0.500,0,1))/2)*2'"),
            "{}",
            f
        );
        assert!(f.contains(":eval=frame,crop=1920:1080:"), "{}", f);
        assert!(f.contains("(0.5+-0.2500*clip("), "{}", f);
        assert!(!f.contains("iw"), "{}", f);
    }

    #[test]
    fn speed_retimes_picture_and_sound_together() {
        assert_eq!(video_speed(&[(0.0, 1.0)]), "");
        assert_eq!(video_speed(&[(0.0, 3.0)]), "setpts=(PTS-STARTPTS)/3,");
        assert_eq!(atempo(1.0), "");
        assert_eq!(atempo(0.5), "atempo=0.5,");
        assert_eq!(atempo(6.0), "atempo=2,atempo=2,atempo=1.5,");
        assert_eq!(atempo(4.0), "atempo=2,atempo=2,");
        let mut parts = vec![];
        assert_eq!(
            audio_speed(&mut parts, 0, 2, &[(0.0, 3.0)]),
            "[2:a]atempo=2,atempo=1.5,"
        );
        assert!(parts.is_empty());
    }

    #[test]
    fn a_speed_ramp_retimes_each_step() {
        // 3x for the first 1.5s of source (0.5s out), then 1x.
        let ramp = [(0.0, 3.0), (1.5, 1.0)];
        assert_eq!(
            video_speed(&ramp),
            "setpts='(if(lt((T-STARTT),1.5),0+((T-STARTT)-0)/3,0.5+((T-STARTT)-1.5)/1))/TB',"
        );
        let mut parts = vec![];
        assert_eq!(audio_speed(&mut parts, 1, 0, &ramp), "[ar1]");
        assert_eq!(parts[0], "[0:a]asplit=2[as1_0][as1_1]");
        assert!(
            parts[1].starts_with(
                "[as1_0]atrim=start=0:end=1.5,asetpts=PTS-STARTPTS,atempo=2,atempo=1.5,"
            ),
            "{}",
            parts[1]
        );
        assert!(
            parts[2].starts_with("[as1_1]atrim=start=1.5,asetpts=PTS-STARTPTS,aformat"),
            "{}",
            parts[2]
        );
        assert_eq!(parts[3], "[at1_0][at1_1]concat=n=2:v=0:a=1[ar1]");
        assert_eq!(crate::timeline::output_time(&ramp, 3.5), 2.5);
        assert_eq!(source_time(&ramp, 2.5), 3.5);
        assert_eq!(source_time(&ramp, 0.25), 0.75);
    }

    #[test]
    fn ass_escapes_braces_and_backslashes() {
        assert_eq!(escape_ass_text("a{b}c"), "a\\{b\\}c");
        assert_eq!(escape_ass_text("x\\Ny"), "x\\\u{2060}Ny");
        assert_eq!(escape_ass_text("one\ntwo"), "one\\Ntwo");
    }

    #[test]
    fn ass_time_is_centiseconds() {
        assert_eq!(ass_time(Duration::from_millis(3_723_456)), "1:02:03.45");
    }

    #[test]
    fn typewriter_reveals_one_character_per_event_keeping_the_rest_invisible() {
        let t = timeline(
            r##"{"clips":[{"color":"#000000","length":3}],"text":[{"text":"Hey","animate":"typewriter","length":1}]}"##,
        );
        let doc = build_ass(&t);
        let events: Vec<&str> = doc.lines().filter(|l| l.starts_with("Dialogue")).collect();
        assert_eq!(events.len(), 3, "{}", doc);
        assert!(events[0].ends_with("H{\\alpha&HFF&}ey"), "{}", events[0]);
        assert!(events[2].ends_with("Hey"), "{}", events[2]);
    }

    fn dialogue(json: &str) -> Vec<String> {
        build_ass(&timeline(json))
            .lines()
            .filter(|l| l.starts_with("Dialogue"))
            .map(String::from)
            .collect()
    }

    #[test]
    fn highlighted_words_reveal_in_turn_over_a_blurred_shadow_and_exit_on_their_own() {
        let e = dialogue(
            r##"{"clips":[{"color":"#000000","length":3}],"text":[{"text":"Hi **you**","length":2,"animate":"words",
                "highlight":"#ff0000","shadow":{"blur":8,"offset":[0,6]},"exit":"slide-down","font":"Inter","weight":"black"}]}"##,
        );
        assert_eq!(e.len(), 4, "{:?}", e);
        // Shadow on layer 0, shifted, blurred, without the highlight color.
        assert!(
            e[0].starts_with("Dialogue: 0,0:00:00.00,0:00:01.70,"),
            "{}",
            e[0]
        );
        assert!(
            e[0].contains("\\bord0\\shad0\\blur8.0\\pos(960,546)"),
            "{}",
            e[0]
        );
        assert!(!e[0].contains("&H0000FF&"), "{}", e[0]);
        // The text: words revealed in turn, the highlight switched on and off.
        assert!(e[2].contains("\\fnInter\\b900"), "{}", e[2]);
        assert!(
            e[2].ends_with("{\\alpha&HFF&\\t(0,200,\\1a&H00&\\3a&H00&\\4a&H60&)}Hi {\\alpha&HFF&\\t(250,450,\\1a&H00&\\3a&H00&\\4a&H60&)}{\\1c&H0000FF&}you"),
            "{}",
            e[2]
        );
        // Then the exit, 300ms long, sliding down.
        assert!(
            e[3].starts_with("Dialogue: 1,0:00:01.70,0:00:02.00,"),
            "{}",
            e[3]
        );
        assert!(e[3].contains("\\move(960,540,960,594,0,300)"), "{}", e[3]);
    }

    #[test]
    fn texts_clear_a_bar_on_their_edge_and_split_sizes_its_two_lines() {
        let e = dialogue(
            r##"{"clips":[{"color":"#000000","length":3}],"bars":[{"position":"top","height":120,"color":"#000000"}],
                "text":[{"text":"Top","position":"top","animate":"none"},{"text":"MEET\nKuroko","preset":"split","animate":"none"}]}"##,
        );
        // margin 0.08*1080 = 86 < 120 + 22: moved down to 142.
        assert!(e[0].contains("\\an8\\pos(960,142)}Top"), "{}", e[0]);
        assert!(
            e[1].ends_with("{\\fs35\\fsp6.5}MEET\\N{\\fs140\\fsp0}Kuroko"),
            "{}",
            e[1]
        );
    }

    #[test]
    fn spaced_lines_enter_one_after_another_and_leave_together() {
        let e = dialogue(
            r##"{"clips":[{"color":"#000000","length":3}],"text":[{"text":"One\nTwo","length":2,"line_height":1.5,"animate":"none"}]}"##,
        );
        assert!(
            e[0].starts_with("Dialogue: 1,0:00:00.00,0:00:02.00,"),
            "{}",
            e[0]
        );
        assert!(
            e[1].starts_with("Dialogue: 1,0:00:00.15,0:00:02.00,"),
            "{}",
            e[1]
        );
    }

    #[test]
    fn measured_texts_get_a_rounded_box_a_marker_a_ticker_and_rising_letters() {
        let dir = std::env::temp_dir().join("vidcapture-measure-test");
        std::fs::create_dir_all(&dir).unwrap();
        let font = dir.join("Brand.ttf");
        std::fs::write(&font, crate::font::tests::tiny("Brand", 700)).unwrap();
        let e = dialogue(&format!(
            r##"{{"clips":[{{"color":"#000000","length":3}}],"fonts":[{:?}],"font":"Brand","text":[
                {{"text":"AB","preset":"badge","radius":1000,"animate":"none"}},
                {{"text":"A**B**","marker":"#ff0000","animate":"none"}},
                {{"text":"AB","animate":"ticker"}},
                {{"text":"AB","animate":"chars-up"}},
                {{"text":"A","preset":"badge","radius":1000,"animate":"none"}}]}}"##,
            font
        ));
        // Badge: "AB" is 30.2 px of glyphs plus 2 × 4.3 px spacing, padded
        // by 8.6 px: a 56.2 × 47.5 pill whose radius is half its height.
        assert!(
            e[0].starts_with("Dialogue: 0,")
                && e[0].contains(
                    "\\an8\\1c&H5777D9&\\1a&H00&\\bord0\\shad0\\p1\\pos(960,348)}m 23.8 0 l 32.4 0"
                ),
            "{}",
            e[0]
        );
        assert!(
            e[1].starts_with("Dialogue: 1,") && e[1].contains("\\3a&HFF&\\4a&HFF&"),
            "{}",
            e[1]
        );
        // Marker: under "B" only, growing from its left edge.
        assert!(e[2].contains("\\fscx0\\t(250,600,\\fscx100)"), "{}", e[2]);
        // Without a highlight color the marked word keeps the text's color.
        assert!(e[3].ends_with("}AB"), "{}", e[3]);
        // Ticker: 91.8 px wide, from off the right edge to off the left one.
        assert!(
            e[4].contains("\\fad(0,200)\\move(1966,540,-46,540)"),
            "{}",
            e[4]
        );
        // chars-up: one rising event per letter, the second a step later.
        assert_eq!(e.len(), 9, "{:?}", e);
        assert!(e[5].contains("\\move(") && e[5].ends_with("}A"), "{}", e[5]);
        assert!(
            e[6].starts_with("Dialogue: 1,0:00:00.04,") && e[6].ends_with("}B"),
            "{}",
            e[6]
        );
        // A box narrower than it is tall rounds into a circle, not a bowtie.
        assert!(e[7].contains("}m 19.9 0 l 19.9 0"), "{}", e[7]);
    }

    #[test]
    fn effects_take_strength_and_fades_and_bars_animate_from_their_edge() {
        let g = graph(&timeline(
            r##"{"size":"640x360","clips":[{"color":"#000000","length":4}],
                "bars":[{"position":"top","height":40,"color":["#000000","#000000@0"],"animate":"close","from":0,"to":2},
                        {"position":"bottom","height":30,"animate":"slide","direction":"right","over":0.5,"accent":{"color":"#ff0000","width":2},"from":0,"to":2}],
                "effects":[{"type":"vignette","from":0,"to":1},
                           {"type":"vignette","from":0,"to":1,"strength":0.5},
                           {"type":"grain","from":1,"to":2,"strength":0.5,"fade_in":0.5},
                           {"type":"shake","from":2,"to":3,"frequency":2},
                           {"type":"spotlight","from":3,"to":4,"rect":[0.25,0.25,0.5,0.5]}]}"##,
        ));
        // Close: the top bar slides down from above the frame, and back.
        assert!(g.contains("overlay=x=0:y='-40*(1-"), "{g}");
        // A gradient bar is drawn once; the accent sits on the inner edge.
        assert!(
            g.contains("geq=r='0+(0)*Y/H'") && g.contains("a='255+(-255)*Y/H'"),
            "{g}"
        );
        assert!(g.contains("drawbox=x=0:y=0:w=iw:h=2:color=#ff0000"), "{g}");
        assert!(g.contains("overlay=x='if(lt(t,0.000+0.500),W-W*"), "{g}");
        // Full strength stays a filter in the chain; less is mixed in.
        assert!(
            g.contains("vignette=angle=PI/4:enable='between(t,0.000,1.000)'"),
            "{g}"
        );
        assert!(
            g.contains(
                "[ea1][ef1]blend=all_mode=normal:all_opacity=0.5:enable='between(t,0.000,1.000)'"
            ),
            "{g}"
        );
        // Grain scales its noise and fades in over T.
        assert!(g.contains("[eb2]noise=alls=9:allf=t+u[ef2]"), "{g}");
        assert!(g.contains("[ea2][ef2]blend=all_expr='B*1*1*clip((T-1.000)/0.500,0,1)+A*(1-1*1*clip((T-1.000)/0.500,0,1))'"), "{g}");
        // Shake moves a copy 2% larger instead of cropping the whole video.
        assert!(g.contains("scale=trunc(iw*1.02/2)*2+2:trunc(ih*1.02/2)*2+2,crop=640:360:x='(iw-ow)/2+6.4*1*sin(t*106.00)':y='(ih-oh)/2+3.6*1*cos"), "{g}");
        // Spotlight: a mask drawn once, placed at the effect's start.
        assert!(
            g.contains("setpts=PTS+3.000/TB[sp4]") && g.contains("[eb4][sp4]overlay"),
            "{g}"
        );
        // A full replacement is overlaid in its window, the picture outside.
        assert!(
            g.contains("[ea3][ef3]overlay=0:0:enable='between(t,2.000,3.000)'[vx3]"),
            "{g}"
        );
    }

    #[test]
    fn a_counter_counts_up_to_the_number_frame_by_frame() {
        let e = dialogue(
            r##"{"clips":[{"color":"#000000","length":3}],"text":[{"text":"$98.5k","length":1,"animate":"counter"}]}"##,
        );
        // 60% of 1s at 30fps: 18 steps after the first.
        assert_eq!(e.len(), 19, "{:?}", e);
        assert!(e[0].ends_with("$0.0k"), "{}", e[0]);
        assert!(
            e[18].ends_with("$98.5k") && e[18].contains("\\fad(0,200)"),
            "{}",
            e[18]
        );
    }

    #[test]
    fn text_color_is_written_in_ass_byte_order() {
        let t = timeline(
            r##"{"clips":[{"color":"#000000","length":3}],"text":[{"text":"Hi","color":"#112233@0.5","animate":"none"}]}"##,
        );
        let doc = build_ass(&t);
        assert!(doc.contains("\\1c&H332211&\\1a&H80&"), "{}", doc);
    }
}
