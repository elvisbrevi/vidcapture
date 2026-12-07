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
    let sizes: Vec<Option<&String>> = if args.variants.is_empty() {
        vec![args.size.as_ref()]
    } else {
        args.variants.iter().map(Some).collect()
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
    };

    if args.check {
        let resolved: Vec<_> = sizes.iter().map(|s| resolve_at(*s)).collect();
        let report = if args.variants.is_empty() {
            check_report(&resolved[0])
        } else {
            serde_json::Value::Object(
                args.variants
                    .iter()
                    .zip(&resolved)
                    .map(|(size, r)| (size.clone(), check_report(r)))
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
        let variant = size.filter(|_| !args.variants.is_empty());
        written.extend(render_one(&args, &path, resolve_at(size), variant)?);
    }
    Ok(written)
}

/// Render one size of the timeline, then the extra files asked for.
fn render_one(
    args: &RenderArgs,
    path: &Path,
    resolved: Result<Timeline, Vec<Issue>>,
    variant: Option<&String>,
) -> anyhow::Result<Vec<PathBuf>> {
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
    if let Some(at) = args.poster
        && at >= timeline.duration()
    {
        anyhow::bail!(
            "--poster {}s is past the end of the {}s video",
            ffmpeg::format_seconds(at),
            ffmpeg::format_seconds(timeline.duration())
        );
    }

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
    let result = (|| {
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
    result?;

    let seconds = timeline.duration().as_secs_f64();
    eprintln!("Rendered {:.1}s to {}", seconds, output_path.display());
    let mut written = vec![output_path.clone()];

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
    for (wanted, extension) in [
        (args.web, "web.mp4"),
        (args.gif, "gif"),
        (args.webm, "webm"),
        (args.poster.is_some(), "poster.png"),
    ] {
        if !wanted {
            continue;
        }
        let file = output::avoid_collision(&output_path.with_extension(extension));
        run_ffmpeg(
            build_extra_command(&output_path, &file, args.poster),
            &file,
            args.verbose,
        )?;
        eprintln!("Saved {}", file.display());
        written.push(file);
    }
    Ok(written)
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
    let keys = follow_activity(&args.source, range.start, range.length, 1.0, args.verbose)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&zoom::keys_to_json(&keys)).expect("keys are JSON")
    );
    Ok(())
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
                "zoom": if c.auto_zoom { serde_json::json!("auto") } else { serde_json::json!(c.zoom.len()) },
            })).collect::<Vec<_>>(),
            "text": t.texts.len(),
            "bars": t.bars.len(),
            "audio": t.audio.len(),
            "effects": t.effects.len(),
            "warnings": timeline::warnings(t).iter().map(Issue::to_json).collect::<Vec<_>>(),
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
                clip.zoom = follow_activity(path, *start, clip.length, clip.speed, verbose)?;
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
                    let grow = (frame.0 as f64 / win.w as f64)
                        .min(frame.1 as f64 / (win.h + win.bar) as f64);
                    for k in clip.zoom.iter_mut().filter(|k| k.scale > 1.0) {
                        k.scale = (k.scale * grow).min(6.0);
                    }
                } else if let Some(size) = size {
                    zoom::fit_to_frame(&mut clip.zoom, *size, frame, clip.fit);
                }
                eprintln!(
                    "clips[{}]: auto-zoom found {} keyframe(s)",
                    i,
                    clip.zoom.len()
                );
            }
            _ => terminal::print_warning(&format!(
                "clips[{}]: \"zoom\": \"auto\" follows activity in a video; this clip has none",
                i
            )),
        }
    }
    Ok(())
}

/// Keyframes for `length` of rendered clip, which plays the source from
/// `start` at `speed`: activity is read on the source's clock and planned on
/// the clip's, so moves keep their normal pace.
fn follow_activity(
    source: &Path,
    start: Duration,
    length: Duration,
    speed: f64,
    verbose: bool,
) -> anyhow::Result<Vec<timeline::ZoomKey>> {
    let raw = temp_path("gray");
    let ran = run_ffmpeg(
        zoom::build_activity_command(source, start, length.mul_f64(speed), &raw),
        &raw,
        verbose,
    );
    let bytes = ran.and_then(|_| Ok(std::fs::read(&raw)?));
    let _ = std::fs::remove_file(&raw);
    let samples: Vec<_> = zoom::read_activity(&bytes?)
        .into_iter()
        .map(|(t, area)| (t / speed, area))
        .collect();
    Ok(zoom::plan(&samples, length.as_secs_f64()))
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

/// The command that turns the rendered `video` into `file`: a web copy, a
/// GIF, a WebM, or the `poster` frame, chosen by the file's extension.
fn build_extra_command(
    video: &Path,
    file: &Path,
    poster: Option<Duration>,
) -> std::process::Command {
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-y", "-hide_banner"]);
    let name = file.to_string_lossy();
    if name.ends_with(".poster.png") {
        let at = ffmpeg::format_seconds(poster.unwrap_or_default());
        cmd.args(["-ss", &at]).arg("-i").arg(video);
        cmd.args(["-frames:v", "1", "-update", "1"]);
    } else if name.ends_with(".gif") {
        cmd.arg("-i").arg(video);
        // One pass that builds its own palette keeps the colors clean.
        cmd.args([
            "-vf",
            "fps=12,scale=480:-2:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse",
            "-an",
        ]);
    } else if name.ends_with(".webm") {
        cmd.arg("-i").arg(video);
        cmd.args([
            "-c:v",
            "libvpx-vp9",
            "-crf",
            "32",
            "-b:v",
            "0",
            "-row-mt",
            "1",
            "-c:a",
            "libopus",
        ]);
    } else {
        cmd.arg("-i").arg(video);
        // The shorter side is at most 720 px, so vertical videos shrink too.
        cmd.args([
            "-vf",
            "scale='if(gt(iw,ih),-2,min(720,iw))':'if(gt(iw,ih),min(720,ih),-2)'",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "26",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "copy",
            "-movflags",
            "+faststart",
        ]);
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
