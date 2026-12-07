//! Render orchestration: reads a timeline, validates it, works out auto-zoom,
//! writes the text document, and runs the one ffmpeg pass that renders it.
//! Also `zoom`, which prints the auto-zoom keyframes for a video.
//!
//! `--check` and validation failures speak JSON on stdout, so an agent can
//! read every problem and fix its own timeline.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::cli::{RenderArgs, ZoomArgs};
use crate::compose::{self, Quality};
use crate::ffmpeg;
use crate::platform::Platform;
use crate::timeline::{self, ClipInput, Issue, Timeline};
use crate::{output, terminal, zoom};

/// Frames in a preview's contact sheet.
const SHEET_COLUMNS: u32 = 4;
const SHEET_ROWS: u32 = 2;

/// Every file written; none for `--schema` and `--check`.
pub fn run(args: RenderArgs) -> anyhow::Result<Vec<PathBuf>> {
    if args.schema {
        println!("{}", timeline::SCHEMA);
        return Ok(vec![]);
    }
    let path = args
        .timeline
        .clone()
        .expect("clap requires a timeline unless --schema");
    let json = std::fs::read_to_string(&path)
        .map_err(|e| anyhow::anyhow!("Cannot read timeline {}: {}", path.display(), e))?;
    let base_dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();

    // `--size` or each of `--variants` replaces the timeline's own size.
    let variants: Vec<&String> = args
        .variants
        .iter()
        .enumerate()
        .filter(|(i, v)| !args.variants[..*i].contains(v))
        .map(|(_, v)| v)
        .collect();
    let sizes: Vec<Option<&String>> = if variants.is_empty() {
        vec![args.size.as_ref()]
    } else {
        variants.iter().copied().map(Some).collect()
    };
    let resolve_at = |size: Option<&String>| {
        timeline::parse(&json)
            .map_err(|issue| vec![issue])
            .and_then(|mut spec| {
                if let Some(size) = size {
                    spec.size = Some(size.clone());
                }
                timeline::resolve(spec, &base_dir, &ffmpeg::probe_media)
            })
            .and_then(|t| match poster_issue(&t, args.poster) {
                Some(issue) => Err(vec![issue]),
                None => Ok(t),
            })
    };

    if args.check {
        let resolved: Vec<_> = sizes.iter().map(|s| resolve_at(*s)).collect();
        let report = if variants.is_empty() {
            check_report(&resolved[0])
        } else {
            serde_json::Value::Object(
                variants
                    .iter()
                    .zip(&resolved)
                    .map(|(size, r)| (size.to_string(), check_report(r)))
                    .collect(),
            )
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("report is JSON")
        );
        let problems: usize = resolved
            .iter()
            .filter_map(|r| r.as_ref().err())
            .map(Vec::len)
            .sum();
        if problems > 0 {
            anyhow::bail!("timeline has {} problem(s)", problems);
        }
        return Ok(vec![]);
    }

    let mut written = vec![];
    for size in sizes {
        let variant = size.filter(|_| !variants.is_empty());
        if let Err(e) = render_one(&args, &path, resolve_at(size), variant, &mut written) {
            if written.is_empty() {
                return Err(e);
            }
            // Finished files stay, so a retry should redo only what failed.
            let kept: Vec<String> = written.iter().map(|p| p.display().to_string()).collect();
            anyhow::bail!(
                "{e}\nThese files were finished and kept: {}",
                kept.join(", ")
            );
        }
    }
    Ok(written)
}

/// `--poster` must land on a frame of the video.
fn poster_issue(timeline: &Timeline, poster: Option<Duration>) -> Option<Issue> {
    let at = poster?;
    let last_frame = timeline.duration().as_secs_f64() - 1.0 / timeline.fps as f64;
    (at.as_secs_f64() > last_frame).then(|| {
        Issue::new(
            "invalid_poster",
            "--poster",
            format!(
                "--poster {}s is past the last frame of the {}s video.",
                ffmpeg::format_seconds(at),
                ffmpeg::format_seconds(timeline.duration())
            ),
            "Pick a time inside the video, e.g. when the title is on screen.",
        )
    })
}

/// The extra files `render` can write beside the video.
#[derive(Clone, Copy)]
enum Extra {
    Web,
    Gif,
    Webm,
    Poster(Duration),
}

/// Render one size of the timeline, then the extra files asked for.
fn render_one(
    args: &RenderArgs,
    path: &Path,
    resolved: Result<Timeline, Vec<Issue>>,
    variant: Option<&String>,
    written: &mut Vec<PathBuf>,
) -> anyhow::Result<()> {
    let mut timeline = resolved.map_err(|issues| {
        let lines: Vec<String> = issues
            .iter()
            .map(|i| format!("  {}: {} {}", i.path, i.message, i.hint))
            .collect();
        anyhow::anyhow!(
            "timeline has {} problem(s):\n{}",
            issues.len(),
            lines.join("\n")
        )
    })?;
    for w in timeline::warnings(&timeline) {
        terminal::print_warning(&format!("{}: {} {}", w.path, w.message, w.hint));
    }
    resolve_auto_zoom(&mut timeline, args.verbose)?;

    let quality = if args.preview {
        Quality::Preview
    } else {
        Quality::Final
    };
    let output_path = output::resolve_render_output_path(
        path,
        args.output.as_deref(),
        args.preview,
        variant.map(String::as_str),
    )?;

    let ass_path = (!timeline.texts.is_empty()).then(|| temp_path("ass"));
    let mut cursor_paths = vec![];
    for (i, clip) in timeline.clips.iter_mut().enumerate() {
        if let Some(doc) = compose::build_cursor_ass(clip) {
            let file = temp_path(&format!("cursor{i}.ass"));
            cursor_paths.push((file.clone(), doc));
            clip.pointer
                .as_mut()
                .expect("a cursor comes from a log")
                .ass = Some(file);
        }
    }
    let result = (|| {
        for (file, doc) in &cursor_paths {
            std::fs::write(file, doc)?;
        }
        if let Some(ass) = &ass_path {
            std::fs::write(ass, compose::build_ass(&timeline))?;
            if !timeline.fonts.is_empty() {
                let dir = compose::fonts_dir(ass);
                std::fs::create_dir_all(&dir)?;
                for font in &timeline.fonts {
                    std::fs::copy(font, dir.join(font.file_name().expect("a font is a file")))?;
                }
            }
        }
        run_ffmpeg(
            compose::build_render_command(&timeline, ass_path.as_deref(), &output_path, quality),
            &output_path,
            args.verbose,
        )
    })();
    if let Some(ass) = &ass_path {
        let _ = std::fs::remove_file(ass);
        let _ = std::fs::remove_dir_all(compose::fonts_dir(ass));
    }
    for (file, _) in cursor_paths {
        let _ = std::fs::remove_file(file);
    }
    result?;

    let seconds = timeline.duration().as_secs_f64();
    eprintln!("Rendered {:.1}s to {}", seconds, output_path.display());
    written.push(output_path.clone());

    if args.preview {
        let sheet = output::avoid_collision(&output_path.with_extension("png"));
        run_ffmpeg(
            build_sheet_command(&output_path, &sheet, timeline.duration()),
            &sheet,
            args.verbose,
        )?;
        eprintln!("Contact sheet saved to {}", sheet.display());
        written.push(sheet);
    }
    let extras = [
        args.web.then_some((Extra::Web, "web.mp4")),
        args.gif.then_some((Extra::Gif, "gif")),
        args.webm.then_some((Extra::Webm, "webm")),
        args.poster.map(|at| (Extra::Poster(at), "poster.png")),
    ];
    for (extra, extension) in extras.into_iter().flatten() {
        let file = output::avoid_collision(&output_path.with_extension(extension));
        run_ffmpeg(
            build_extra_command(&output_path, &file, extra),
            &file,
            args.verbose,
        )?;
        // ffmpeg exits 0 when a seek finds no frame, and writes nothing.
        if !file.is_file() {
            anyhow::bail!(
                "ffmpeg wrote no {}; pick an earlier --poster time",
                file.display()
            );
        }
        eprintln!("Saved {}", file.display());
        written.push(file);
    }
    Ok(())
}

pub fn run_zoom(args: ZoomArgs) -> anyhow::Result<()> {
    if !args.source.is_file() {
        anyhow::bail!("Source file not found: {}", args.source.display());
    }
    let info = ffmpeg::probe_media(&args.source).map_err(anyhow::Error::msg)?;
    if info.duration.is_none() && args.to.is_none() && args.length.is_none() {
        anyhow::bail!(
            "{} does not report its length; give --to or --length",
            args.source.display()
        );
    }
    let range = args
        .validate_range(info.duration.unwrap_or(Duration::MAX))
        .map_err(anyhow::Error::msg)?;
    // A `start --log-input` recording zooms on its clicks and typing; with
    // none in the range, or no readable log, on the pixels that change.
    let length = range.length.as_secs_f64();
    let from_log = std::fs::read_to_string(crate::input_log::sidecar_path(&args.source))
        .ok()
        .and_then(|json| serde_json::from_str::<crate::input_log::InputLog>(&json).ok())
        .map(|log| {
            zoom::plan(
                &zoom::pointer_samples(&log, range.start.as_secs_f64(), length, &[(0.0, 1.0)]),
                length,
            )
        });
    let keys = match from_log {
        Some(keys) if !keys.is_empty() => keys,
        _ => {
            follow_activity(
                &args.source,
                range.start,
                range.length,
                &[(0.0, 1.0)],
                false,
                args.verbose,
            )?
            .0
        }
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&zoom::keys_to_json(&keys)).expect("keys are JSON")
    );
    Ok(())
}

/// Width of the frames `--check` samples: plenty to judge brightness.
const SAMPLE_WIDTH: u32 = 192;
/// Samples a second, so a sampled frame is at most 50 ms from its time.
const SAMPLE_RATE: f64 = 10.0;

/// Warnings that need the picture, from one ffmpeg pass over the timeline
/// without its text: a text with no backing on footage close to its own
/// brightness, and a first frame of one flat color.
fn picture_warnings(t: &Timeline) -> Vec<Issue> {
    let (w, h) = (t.width as f64, t.height as f64);
    let (sw, sh) = (
        SAMPLE_WIDTH,
        ((SAMPLE_WIDTH as f64 * h / w / 2.0).round() as u32 * 2).max(2),
    );
    let texts: Vec<(usize, &timeline::Text)> = t
        .texts
        .iter()
        .enumerate()
        .filter(|(_, x)| !compose::text_backed(x))
        .collect();
    let last = texts
        .iter()
        .map(|(_, x)| (x.start + x.length / 2).as_secs_f64())
        .fold(0.0, f64::max);
    let length = format!("{:.3}", last + 1.0 / SAMPLE_RATE);
    let mut cmd = compose::render_graph(t, None, Quality::Preview);
    cmd.args([
        "-map",
        "[vout]",
        "-r",
        &SAMPLE_RATE.to_string(),
        "-s",
        &format!("{sw}x{sh}"),
    ])
    .args([
        "-pix_fmt", "gray", "-t", &length, "-f", "rawvideo", "pipe:1",
    ])
    .args(["-map", "[aout]", "-t", &length, "-f", "null", "-"]);
    let frame_size = (sw * sh) as usize;
    let frames = match cmd.output() {
        Ok(out) if out.status.success() && out.stdout.len() >= frame_size => out.stdout,
        Ok(out) => {
            return vec![Issue::new(
                "picture_not_checked",
                "clips",
                format!(
                    "ffmpeg could not draw the timeline to check contrast and the first frame: {}",
                    String::from_utf8_lossy(&out.stderr)
                        .trim()
                        .lines()
                        .last()
                        .unwrap_or("")
                ),
                "Run the render with --verbose to see the whole ffmpeg error.",
            )];
        }
        Err(e) => {
            return vec![Issue::new(
                "picture_not_checked",
                "clips",
                format!("Could not start ffmpeg to check the picture: {e}"),
                "Install ffmpeg; `vidcapture help` shows how.",
            )];
        }
    };
    // Luma of one sampled frame as 0..1, from video-range bytes.
    let frame = |at: f64| {
        let k = ((at * SAMPLE_RATE).round() as usize).min(frames.len() / frame_size - 1);
        frames[k * frame_size..(k + 1) * frame_size]
            .iter()
            .map(|&y| ((y as f64 - 16.0) / 219.0).clamp(0.0, 1.0))
            .collect::<Vec<f64>>()
    };
    let mut found = vec![];

    let first = frame(0.0);
    let mean = first.iter().sum::<f64>() / first.len() as f64;
    let spread =
        (first.iter().map(|y| (y - mean).powi(2)).sum::<f64>() / first.len() as f64).sqrt();
    let titled = t
        .texts
        .iter()
        .any(|x| x.start.is_zero() && x.animate == timeline::Animate::None);
    if spread < FLAT_SPREAD && !titled && !matches!(t.clips[0].input, ClipInput::Color { .. }) {
        found.push(Issue::new(
            "flat_first_frame",
            "clips[0]",
            "The first frame is one flat color; feeds such as X use it as the thumbnail.",
            "Start on footage with something in it, or a text at 0s with \"animate\": \"none\".",
        ));
    }

    for (i, text) in texts {
        let at = (text.start + text.length / 2).as_secs_f64();
        let ([x0, y0, x1, y1], _) = compose::text_box(text, t);
        let (cx0, cy0) = (
            (x0 / w * sw as f64).max(0.0) as usize,
            (y0 / h * sh as f64).max(0.0) as usize,
        );
        let cx1 = ((x1 / w * sw as f64).ceil() as usize).clamp(cx0 + 1, sw as usize);
        let cy1 = ((y1 / h * sh as f64).ceil() as usize).clamp(cy0 + 1, sh as usize);
        if cx0 >= sw as usize || cy0 >= sh as usize {
            continue;
        }
        let pixels = frame(at);
        let under: Vec<f64> = (cy0..cy1)
            .flat_map(|y| (cx0..cx1).map(move |x| (x, y)))
            .map(|(x, y)| pixels[y * sw as usize + x])
            .collect();
        let behind = luminance(under.iter().sum::<f64>() / under.len() as f64);
        let c = text.color.unwrap_or(timeline::AssColor {
            r: 255,
            g: 255,
            b: 255,
            alpha: 0,
        });
        let own = 0.2126 * luminance(c.r as f64 / 255.0)
            + 0.7152 * luminance(c.g as f64 / 255.0)
            + 0.0722 * luminance(c.b as f64 / 255.0);
        let ratio = (own.max(behind) + 0.05) / (own.min(behind) + 0.05);
        if ratio < MIN_CONTRAST {
            found.push(Issue::new(
                "low_contrast",
                format!("text[{i}]"),
                format!(
                    "At {}s the text is about {:.1}:1 against the picture behind it.",
                    ffmpeg::format_seconds(Duration::from_secs_f64(at)),
                    ratio
                ),
                "Give it a stroke or a shadow, a boxed preset, or a color that stands out: aim for 3:1 or more.",
            ));
        }
    }
    found
}

/// Below this spread of luma (0..1) a frame reads as one flat color.
const FLAT_SPREAD: f64 = 0.02;
/// The contrast ratio large text needs to read (WCAG).
const MIN_CONTRAST: f64 = 3.0;

/// sRGB 0..1 to linear light.
fn luminance(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// The `--check` report: what will be rendered, or every problem found.
fn check_report(resolved: &Result<Timeline, Vec<Issue>>) -> serde_json::Value {
    match resolved {
        Ok(t) => serde_json::json!({
            "ok": true,
            "duration": format!("{}s", ffmpeg::format_seconds(t.duration())),
            "size": format!("{}x{}", t.width, t.height),
            "fps": t.fps,
            "clips": t.clips.iter().zip(t.spans()).map(|(c, (start, end, from, to))| serde_json::json!({
                "id": c.id,
                "start": format!("{}s", ffmpeg::format_seconds(start)),
                "end": format!("{}s", ffmpeg::format_seconds(end)),
                "visible_from": format!("{}s", ffmpeg::format_seconds(from)),
                "visible_to": format!("{}s", ffmpeg::format_seconds(to)),
                "length": format!("{}s", ffmpeg::format_seconds(c.length)),
                "input_log": c.pointer.is_some(),
                "zoom": match (c.auto_zoom, c.zoom_fallback) {
                    (true, true) => serde_json::json!({ "auto": true, "fallback": "center-of-change" }),
                    (true, false) => serde_json::json!("auto"),
                    _ => serde_json::json!(c.zoom.len()),
                },
            })).collect::<Vec<_>>(),
            "text": t.texts.len(),
            "bars": t.bars.len(),
            "audio": t.audio.len(),
            "effects": t.effects.len(),
            "snapped": t.snapped.iter().map(|(path, from, to)| serde_json::json!({
                "path": path,
                "from": format!("{}s", ffmpeg::format_seconds(*from)),
                "to": format!("{}s", ffmpeg::format_seconds(*to)),
            })).collect::<Vec<_>>(),
            "warnings": timeline::warnings(t)
                .into_iter()
                .chain(picture_warnings(t))
                .map(|w| w.to_json())
                .collect::<Vec<_>>(),
        }),
        Err(issues) => serde_json::json!({
            "ok": false,
            "errors": issues.iter().map(Issue::to_json).collect::<Vec<_>>(),
        }),
    }
}

/// Replace every `"zoom": "auto"` with keyframes that follow the footage.
fn resolve_auto_zoom(timeline: &mut Timeline, verbose: bool) -> anyhow::Result<()> {
    for (i, clip) in timeline.clips.iter_mut().enumerate() {
        if !clip.auto_zoom {
            continue;
        }
        match &clip.input {
            ClipInput::Video {
                path, start, size, ..
            } => {
                let drifted;
                // Clicks and typing say where the work is better than pixels;
                // with none in this clip (scrolling, shortcuts), read the pixels.
                let from_log = clip.pointer.as_ref().map(|p| {
                    let samples = zoom::pointer_samples(
                        &p.log,
                        start.as_secs_f64() - p.offset,
                        clip.length.as_secs_f64(),
                        &clip.speed,
                    );
                    zoom::plan(&samples, clip.length.as_secs_f64())
                });
                (clip.zoom, drifted) = match from_log {
                    Some(keys) if !keys.is_empty() => (keys, false),
                    _ => follow_activity(
                        path,
                        *start,
                        clip.length,
                        &clip.speed,
                        clip.zoom_fallback,
                        verbose,
                    )?,
                };
                let frame = (timeline.width, timeline.height);
                if let Some(f) = &clip.frame {
                    let win = compose::window(f, *size, frame.0, frame.1);
                    let rect = (
                        win.x as f64,
                        (win.y + win.bar) as f64,
                        win.w as f64,
                        win.h as f64,
                    );
                    zoom::fit_to_rect(&mut clip.zoom, rect, frame);
                    // The window is smaller than the frame: zoom in that much
                    // further to show the footage as closely; zoom out to 1.
                    // The fallback drift stays the gentle push it promises.
                    let grow = (frame.0 as f64 / win.w as f64)
                        .min(frame.1 as f64 / (win.h + win.bar) as f64);
                    for k in clip.zoom.iter_mut().filter(|k| k.scale > 1.0 && !drifted) {
                        k.scale = (k.scale * grow).min(6.0);
                    }
                } else if let Some(size) = size {
                    zoom::fit_to_frame(&mut clip.zoom, *size, frame, clip.fit);
                }
                if drifted {
                    eprintln!("clips[{i}]: no activity to follow; slow zoom toward what changed");
                } else {
                    eprintln!(
                        "clips[{}]: auto-zoom found {} keyframe(s)",
                        i,
                        clip.zoom.len()
                    );
                }
            }
            _ => terminal::print_warning(&format!(
                "clips[{}]: auto-zoom follows activity in a video; this clip has none, so it does not zoom",
                i
            )),
        }
    }
    Ok(())
}

/// Keyframes for `length` of rendered clip, which plays the source from
/// `start` at its `speed` steps: activity is read on the source's clock and planned on
/// the clip's, so moves keep their normal pace.
fn follow_activity(
    source: &Path,
    start: Duration,
    length: Duration,
    speed: &[(f64, f64)],
    fallback: bool,
    verbose: bool,
) -> anyhow::Result<(Vec<timeline::ZoomKey>, bool)> {
    let raw = temp_path("gray");
    let ran = run_ffmpeg(
        zoom::build_activity_command(
            source,
            start,
            Duration::from_secs_f64(timeline::source_time(speed, length.as_secs_f64())),
            &raw,
        ),
        &raw,
        verbose,
    );
    let bytes = ran.and_then(|_| Ok(std::fs::read(&raw)?));
    let _ = std::fs::remove_file(&raw);
    let samples: Vec<_> = zoom::read_activity(&bytes?)
        .into_iter()
        .map(|(t, area)| (timeline::output_time(speed, t), area))
        .collect();
    Ok(zoom::keys_or_drift(
        &samples,
        length.as_secs_f64(),
        fallback,
    ))
}

/// `columns x rows` evenly spaced frames of `video`, tiled into one image.
fn build_sheet_command(video: &Path, sheet: &Path, length: Duration) -> std::process::Command {
    let frames = SHEET_COLUMNS * SHEET_ROWS;
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-y", "-hide_banner"]).arg("-i").arg(video);
    cmd.arg("-vf").arg(format!(
        "fps={}/{:.3},scale=320:-2,tile={}x{}",
        frames,
        length.as_secs_f64().max(0.1),
        SHEET_COLUMNS,
        SHEET_ROWS
    ));
    cmd.args(["-frames:v", "1", "-update", "1"]).arg(sheet);
    cmd
}

/// The command that turns the rendered `video` into `file`, the `extra` asked for.
fn build_extra_command(video: &Path, file: &Path, extra: Extra) -> std::process::Command {
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-y", "-hide_banner"]);
    if let Extra::Poster(at) = extra {
        cmd.args(["-ss", &ffmpeg::format_seconds(at)]);
    }
    cmd.arg("-i").arg(video);
    match extra {
        Extra::Poster(_) => {
            cmd.args(["-frames:v", "1", "-update", "1"]);
        }
        // The longer side is at most 480 px; one pass builds the palette.
        Extra::Gif => {
            cmd.args([
                "-vf",
                "fps=12,scale='if(gt(iw,ih),min(480,iw),-2)':'if(gt(iw,ih),-2,min(480,ih))':flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse",
                "-an",
            ]);
        }
        Extra::Webm => {
            cmd.args([
                "-c:v",
                "libvpx-vp9",
                "-crf",
                "32",
                "-b:v",
                "0",
                "-row-mt",
                "1",
            ]);
            cmd.args(["-c:a", "libopus"]);
        }
        // The shorter side is at most 720 px, so vertical videos shrink too.
        Extra::Web => {
            cmd.args([
                "-vf",
                "scale='if(gt(iw,ih),-2,min(720,iw))':'if(gt(iw,ih),min(720,ih),-2)'",
            ]);
            cmd.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "26"]);
            cmd.args([
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "copy",
                "-movflags",
                "+faststart",
            ]);
        }
    }
    cmd.arg(file);
    cmd
}

/// Run one ffmpeg pass, removing `output` and explaining the failure if it fails.
fn run_ffmpeg(cmd: std::process::Command, output_path: &Path, verbose: bool) -> anyhow::Result<()> {
    let platform = Platform::current();
    let (status, stderr) = match ffmpeg::run_to_completion(cmd, verbose) {
        Ok(run) => run,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            anyhow::bail!("{}", platform.ffmpeg_not_found_message())
        }
        Err(e) => {
            output::remove_partial_output(output_path);
            return Err(e.into());
        }
    };
    if status.success() {
        return Ok(());
    }
    output::remove_partial_output(output_path);
    if stderr.contains("No such filter: 'ass'") {
        anyhow::bail!(
            "{}",
            platform.missing_filter_message("ass", "libass", "timeline texts")
        );
    }
    if stderr.contains("Option 'fontsdir' not found") {
        anyhow::bail!(
            "This ffmpeg's ass filter cannot load font files (`fonts`). Update ffmpeg: {}, or install the fonts and drop `fonts`.",
            platform.ffmpeg_install_command()
        );
    }
    for (filter, wants) in [
        ("lut3d", "a color-grade with a lut"),
        ("tmix", "motion-blur"),
        ("rgbashift", "glitch and chromatic"),
        ("colorbalance", "a color-grade preset"),
    ] {
        if stderr.contains(&format!("No such filter: '{filter}'")) {
            anyhow::bail!(
                "This ffmpeg has no {filter} filter, which {wants} needs. Update ffmpeg: {}",
                platform.ffmpeg_install_command()
            );
        }
    }
    for (encoder, wants) in [("libvpx-vp9", "--webm"), ("libopus", "--webm")] {
        if stderr.contains(&format!("Unknown encoder '{encoder}'")) {
            anyhow::bail!(
                "This ffmpeg has no {encoder} encoder, which {wants} needs. Update ffmpeg: {}",
                platform.ffmpeg_install_command()
            );
        }
    }
    if stderr.contains("No such filter: 'gradients'") {
        anyhow::bail!(
            "This ffmpeg is older than 4.4 and has no gradients filter, which an aurora background needs. Update ffmpeg: {}",
            platform.ffmpeg_install_command()
        );
    }
    // The tail holds the error; the head is the long filtergraph echo. A
    // crashed ffmpeg logs nothing more, so the status is the only clue.
    // Progress lines end in `\r` and say nothing about the failure.
    let lines: Vec<&str> = stderr
        .split(['\r', '\n'])
        .filter(|l| !l.trim().is_empty() && !l.starts_with("frame="))
        .collect();
    if verbose || lines.is_empty() {
        anyhow::bail!("ffmpeg exited with {}", status);
    }
    anyhow::bail!(
        "ffmpeg exited with {}:\n{}",
        status,
        lines[lines.len().saturating_sub(30)..].join("\n")
    )
}

/// A unique path in the system temp directory.
fn temp_path(extension: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!(
        "vidcapture-{}-{}.{}",
        std::process::id(),
        nanos,
        extension
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A poster must land on a frame: the last one starts one frame before the end.
    #[test]
    fn a_poster_past_the_last_frame_is_an_issue() {
        let spec =
            timeline::parse(r##"{"fps":30,"clips":[{"color":"#000000","length":1}]}"##).unwrap();
        let t = timeline::resolve(spec, Path::new("."), &|_: &Path| Err("none".into())).unwrap();
        let at = |s: f64| poster_issue(&t, Some(Duration::from_secs_f64(s)));
        assert!(at(0.95).is_none());
        assert_eq!(at(0.99).map(|i| i.code), Some("invalid_poster"));
        assert!(poster_issue(&t, None).is_none());
    }

    /// An ffmpeg that crashes mid-render logs no error of its own: the
    /// failure must still say how it ended, without the progress lines.
    #[test]
    fn a_crash_mid_render_is_reported_with_its_signal() {
        let mut cmd = std::process::Command::new("sh");
        cmd.args([
            "-c",
            "printf 'Output #0, mp4\\nframe=  1 fps=0\\rframe=  2 fps=0\\r' >&2; kill -BUS $$",
        ]);

        let err = run_ffmpeg(cmd, Path::new("never-written.mp4"), false)
            .unwrap_err()
            .to_string();

        assert!(err.contains("SIGBUS"), "{}", err);
        assert!(err.ends_with("Output #0, mp4"), "{}", err);
    }
}
