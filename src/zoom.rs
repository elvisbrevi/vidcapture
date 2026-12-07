//! Auto-zoom: zoom keyframes worked out from where the screen changes.
//!
//! A screen recording's activity (the cursor, typing, a menu opening) shows up
//! as pixels that differ from the previous frame. ffmpeg renders those
//! differences as small grayscale frames; each frame's changed area becomes a
//! sample, nearby samples become a region, and each region becomes a zoom in
//! toward it and back out. Reading the footage instead of logging the cursor
//! works on every platform, on any video, with no extra permission.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::ffmpeg::format_seconds;
use crate::input_log::InputLog;
use crate::timeline::{Ease, Fit, ZoomKey};

/// Size of the difference frames analysed: small enough to read fast,
/// fine enough to place a zoom.
pub const GRID_W: usize = 160;
pub const GRID_H: usize = 90;
/// Difference frames per second.
pub const SAMPLE_FPS: u32 = 10;

/// A pixel counts as changed above this difference (0–255).
const CHANGE_THRESHOLD: u8 = 24;
/// Fewer changed pixels than this is compression noise, not activity.
const MIN_CHANGED: usize = 3;
/// A change covering more of the frame than this (scrolling, a page switch)
/// is not something to zoom into.
const MAX_FOCUS_AREA: f64 = 0.25;
/// Samples closer than this belong to one region.
const SAMPLE_GAP: f64 = 0.6;
/// Regions closer than this are merged, so the camera does not bounce.
const REGION_GAP: f64 = 1.0;
const LEAD_IN: f64 = 0.4;
const MOVE: f64 = 0.5;
const MIN_HOLD: f64 = 0.8;
const HOLD_AFTER: f64 = 0.5;
/// How far the fallback drift zooms in over a clip.
const DRIFT_SCALE: f64 = 1.15;

/// Build the ffmpeg command that writes `length` of `source` from `start` as
/// raw grayscale difference frames to `raw_output`.
pub fn build_activity_command(
    source: &Path,
    start: Duration,
    length: Duration,
    raw_output: &Path,
) -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-hide_banner",
        "-ss",
        &format_seconds(start),
        "-t",
        &format_seconds(length),
    ]);
    cmd.arg("-i").arg(source);
    cmd.arg("-vf").arg(format!(
        "fps={},scale={}:{},format=gray,tblend=all_mode=difference",
        SAMPLE_FPS, GRID_W, GRID_H
    ));
    cmd.args(["-an", "-f", "rawvideo", "-pix_fmt", "gray"])
        .arg(raw_output);
    cmd
}

/// The changed area of one difference frame, as fractions of the frame:
/// `(x0, y0, x1, y1)`.
type Area = (f64, f64, f64, f64);

/// Read the raw difference frames into one sample per frame: its time and
/// changed area, if any.
pub fn read_activity(raw: &[u8]) -> Vec<(f64, Option<Area>)> {
    raw.as_chunks::<{ GRID_W * GRID_H }>()
        .0
        .iter()
        .enumerate()
        .map(|(i, frame)| {
            // tblend's first output compares frames 0 and 1.
            let t = (i + 1) as f64 / SAMPLE_FPS as f64;
            let (mut x0, mut y0, mut x1, mut y1, mut n) = (GRID_W, GRID_H, 0, 0, 0);
            for (p, &v) in frame.iter().enumerate() {
                if v > CHANGE_THRESHOLD {
                    let (x, y) = (p % GRID_W, p / GRID_W);
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                    n += 1;
                }
            }
            let area = (n >= MIN_CHANGED).then(|| {
                (
                    x0 as f64 / GRID_W as f64,
                    y0 as f64 / GRID_H as f64,
                    x1 as f64 / GRID_W as f64,
                    y1 as f64 / GRID_H as f64,
                )
            });
            (t, area)
        })
        .collect()
}

struct Region {
    start: f64,
    end: f64,
    area: Area,
}

/// Turn samples into zoom keyframes for a clip `clip_length` seconds long.
pub fn plan(samples: &[(f64, Option<Area>)], clip_length: f64) -> Vec<ZoomKey> {
    let mut regions: Vec<Region> = Vec::new();
    for &(t, area) in samples {
        let Some(a) = area else { continue };
        if (a.2 - a.0) * (a.3 - a.1) > MAX_FOCUS_AREA {
            continue;
        }
        match regions.last_mut() {
            Some(r) if t - r.end <= SAMPLE_GAP => {
                r.end = t;
                r.area = (
                    r.area.0.min(a.0),
                    r.area.1.min(a.1),
                    r.area.2.max(a.2),
                    r.area.3.max(a.3),
                );
            }
            _ => regions.push(Region {
                start: t,
                end: t,
                area: a,
            }),
        }
    }
    let mut merged: Vec<Region> = Vec::new();
    for r in regions {
        match merged.last_mut() {
            Some(m) if r.start - m.end < REGION_GAP => {
                m.end = r.end;
                m.area = (
                    m.area.0.min(r.area.0),
                    m.area.1.min(r.area.1),
                    m.area.2.max(r.area.2),
                    m.area.3.max(r.area.3),
                );
            }
            _ => merged.push(r),
        }
    }

    let mut keys: Vec<ZoomKey> = Vec::new();
    for r in merged {
        let (w, h) = (r.area.2 - r.area.0, r.area.3 - r.area.1);
        let scale = (0.6 / w.max(h).max(0.01)).clamp(1.4, 2.2);
        // Keep the whole zoomed view inside the frame.
        let half = 0.5 / scale;
        let center = (
            ((r.area.0 + r.area.2) / 2.0).clamp(half, 1.0 - half),
            ((r.area.1 + r.area.3) / 2.0).clamp(half, 1.0 - half),
        );
        let mut at = (r.start - LEAD_IN).max(0.0);
        // If the previous zoom has not finished going back out, move straight
        // to this region instead.
        if let Some(prev) = keys.last()
            && prev.scale == 1.0
            && at < secs(prev.at)
        {
            keys.pop();
        }
        if let Some(prev) = keys.last() {
            at = at.max(secs(prev.at + prev.over));
        }
        if at + MOVE >= clip_length {
            break;
        }
        keys.push(key(at, scale, Some(center)));
        let out = (r.end + HOLD_AFTER).max(at + MOVE + MIN_HOLD);
        if out + MOVE < clip_length {
            keys.push(key(out, 1.0, None));
        }
    }
    keys
}

/// `plan`'s keyframes, or with `fallback` and nothing to plan, the `drift`;
/// `true` when it drifted.
pub fn keys_or_drift(
    samples: &[(f64, Option<Area>)],
    clip_length: f64,
    fallback: bool,
) -> (Vec<ZoomKey>, bool) {
    let keys = plan(samples, clip_length);
    if keys.is_empty() && fallback {
        return (drift(samples, clip_length), true);
    }
    (keys, false)
}

/// Half the side of the area a click or key press stands for.
const POINTER_REACH: f64 = 0.04;

/// Samples for `plan` from an input log instead of the footage: each click
/// at its spot, and each key press where the last click put the caret (or
/// the pointer, before any click). `begin` is the log time of the clip's first
/// source frame; times come out on the clip's rendered clock.
pub fn pointer_samples(
    log: &InputLog,
    begin: f64,
    clip_length: f64,
    speed: &[(f64, f64)],
) -> Vec<(f64, Option<Area>)> {
    let fraction = |x: f64, y: f64| (x / log.screen[0].max(1.0), y / log.screen[1].max(1.0));
    let area = |(x, y): (f64, f64)| {
        Some((
            (x - POINTER_REACH).max(0.0),
            (y - POINTER_REACH).max(0.0),
            (x + POINTER_REACH).min(1.0),
            (y + POINTER_REACH).min(1.0),
        ))
    };
    let mut events: Vec<(f64, (f64, f64))> = log
        .clicks
        .iter()
        .map(|c| (c[0], fraction(c[1], c[2])))
        .collect();
    for &t in &log.keys {
        let caret = log
            .clicks
            .iter()
            .rev()
            .find(|c| c[0] <= t)
            .map(|c| fraction(c[1], c[2]))
            .or_else(|| {
                let m = log.moves.iter().rev().find(|m| m[0] <= t)?;
                Some(fraction(m[1], m[2]))
            });
        if let Some(at) = caret {
            events.push((t, at));
        }
    }
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    // On another display (macOS reports global points), not on this recording.
    let on_screen = |(x, y): (f64, f64)| (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y);
    events
        .into_iter()
        .filter(|&(_, at)| on_screen(at))
        .map(|(t, at)| (crate::timeline::output_time(speed, t - begin), area(at)))
        .filter(|(t, _)| (0.0..clip_length).contains(t))
        .collect()
}

/// Fallback when `plan` finds nothing: zoom from 1 to `DRIFT_SCALE` over the
/// whole clip toward the average center of the changes (or the middle), so
/// one page switch does not outweigh a pane that scrolls all along.
pub fn drift(samples: &[(f64, Option<Area>)], clip_length: f64) -> Vec<ZoomKey> {
    let centers: Vec<(f64, f64)> = samples
        .iter()
        .filter_map(|s| s.1)
        .map(|a| ((a.0 + a.2) / 2.0, (a.1 + a.3) / 2.0))
        .collect();
    let half = 0.5 / DRIFT_SCALE;
    let n = centers.len() as f64;
    let center = if centers.is_empty() {
        (0.5, 0.5)
    } else {
        (
            (centers.iter().map(|c| c.0).sum::<f64>() / n).clamp(half, 1.0 - half),
            (centers.iter().map(|c| c.1).sum::<f64>() / n).clamp(half, 1.0 - half),
        )
    };
    let mut k = key(0.0, DRIFT_SCALE, Some(center));
    k.over = Duration::from_secs_f64(clip_length);
    k.ease = Ease::Linear;
    vec![k]
}

fn key(at: f64, scale: f64, center: Option<(f64, f64)>) -> ZoomKey {
    let round = |v: f64| (v * 100.0).round() / 100.0;
    ZoomKey {
        at: Duration::from_millis((at * 1000.0).round() as u64),
        over: Duration::from_secs_f64(MOVE),
        scale: round(scale),
        center: center.map(|(x, y)| (round(x), round(y))),
        ease: Ease::Smooth,
    }
}

fn secs(d: Duration) -> f64 {
    d.as_secs_f64()
}

/// Move keyframe centers from the source's frame to the output frame the
/// clip is fitted into: letterboxed by `contain`, cropped by `cover`.
pub fn fit_to_frame(keys: &mut [ZoomKey], source: (u32, u32), frame: (u32, u32), fit: Fit) {
    let (sw, sh) = (source.0 as f64, source.1 as f64);
    let (w, h) = (frame.0 as f64, frame.1 as f64);
    let s = match fit {
        Fit::Contain => (w / sw).min(h / sh),
        Fit::Cover => (w / sw).max(h / sh),
    };
    let (dw, dh) = (sw * s, sh * s);
    fit_to_rect(keys, ((w - dw) / 2.0, (h - dh) / 2.0, dw, dh), frame);
}

/// Move keyframe centers from the source's frame to where it is drawn in the
/// output frame: `rect` is its `(x, y, width, height)` in pixels.
pub fn fit_to_rect(keys: &mut [ZoomKey], rect: (f64, f64, f64, f64), frame: (u32, u32)) {
    let (w, h) = (frame.0 as f64, frame.1 as f64);
    let (x0, y0, dw, dh) = rect;
    let round = |v: f64| (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
    for k in keys {
        if let Some((x, y)) = k.center {
            k.center = Some((round((x0 + x * dw) / w), round((y0 + y * dh) / h)));
        }
    }
}

/// Keyframes as the timeline writes them, ready to paste into a clip's `zoom`.
pub fn keys_to_json(keys: &[ZoomKey]) -> serde_json::Value {
    keys.iter()
        .map(|k| {
            let mut v = serde_json::json!({
                "at": format!("{}s", format_seconds(k.at)),
                "scale": k.scale,
                "over": format!("{}s", format_seconds(k.over)),
            });
            if let Some((x, y)) = k.center {
                v["center"] = serde_json::json!([x, y]);
            }
            v
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page-sized change is too big to zoom into, so the fallback drifts
    /// slowly toward its center over the whole clip.
    #[test]
    fn drift_zooms_slowly_toward_everything_that_changed() {
        let samples = [
            (0.5, Some((0.0, 0.5, 1.0, 1.0))),
            (0.6, Some((0.0, 0.5, 1.0, 1.0))),
            (1.0, None),
        ];
        assert!(plan(&samples, 4.0).is_empty());
        let keys = drift(&samples, 4.0);
        assert_eq!(keys.len(), 1);
        assert_eq!(
            (keys[0].scale, keys[0].over),
            (1.15, Duration::from_secs(4))
        );
        assert_eq!(keys[0].center, Some((0.5, 0.57)));
        assert_eq!(drift(&[], 4.0)[0].center, Some((0.5, 0.5)));
    }

    /// Clicks zoom where they land; typing zooms where the last click put the
    /// caret; nothing off the recorded screen counts.
    #[test]
    fn a_log_zooms_on_its_clicks_and_typing() {
        let log = InputLog {
            version: 1,
            screen: [1000.0, 500.0],
            moves: vec![[0.0, 100.0, 100.0]],
            clicks: vec![[2.0, 800.0, 400.0], [2.1, 1500.0, 400.0]],
            keys: vec![1.0, 2.5],
        };
        // The clip starts 0.5s into the log and plays at double speed.
        let samples = pointer_samples(&log, 0.5, 5.0, &[(0.0, 2.0)]);
        let at =
            |s: &(f64, Option<Area>)| (s.0, s.1.map(|a| ((a.0 + a.2) / 2.0, (a.1 + a.3) / 2.0)));
        assert_eq!(at(&samples[0]), (0.25, Some((0.1, 0.2))));
        assert_eq!(at(&samples[1]), (0.75, Some((0.8, 0.8))));
        // The click on another display, and the typing after it, are not here.
        assert_eq!(samples.len(), 2);
        assert!(!plan(&samples, 5.0).is_empty());
    }

    fn frame_with_box(x0: usize, y0: usize, x1: usize, y1: usize) -> Vec<u8> {
        let mut f = vec![0u8; GRID_W * GRID_H];
        for y in y0..y1 {
            for x in x0..x1 {
                f[y * GRID_W + x] = 200;
            }
        }
        f
    }

    #[test]
    fn read_activity_finds_the_changed_box_and_ignores_noise() {
        let mut raw = frame_with_box(40, 45, 48, 54);
        raw.extend(vec![0u8; GRID_W * GRID_H]);
        let mut noisy = vec![0u8; GRID_W * GRID_H];
        noisy[5] = 255;
        raw.extend(noisy);
        let s = read_activity(&raw);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0], (0.1, Some((0.25, 0.5, 0.3, 0.6))));
        assert_eq!(s[1].1, None);
        assert_eq!(s[2].1, None);
    }

    #[test]
    fn one_burst_of_activity_zooms_in_before_it_and_out_after() {
        let small = Some((0.70, 0.70, 0.75, 0.75));
        let samples: Vec<_> = (0..60)
            .map(|i| {
                let t = i as f64 / 10.0;
                (t, (2.0..=3.0).contains(&t).then_some(small).flatten())
            })
            .collect();
        let keys = plan(&samples, 6.0);
        assert_eq!(keys.len(), 2, "{:?}", keys);
        assert_eq!(keys[0].at, Duration::from_millis(1600));
        assert_eq!(keys[0].scale, 2.2);
        assert_eq!(keys[1].scale, 1.0);
        assert_eq!(keys[1].at, Duration::from_millis(3500));
        // Centered on the activity, pulled in so the view stays in frame.
        let (cx, cy) = keys[0].center.unwrap();
        assert!(
            (0.7..=0.78).contains(&cx) && (0.7..=0.78).contains(&cy),
            "{:?}",
            keys[0]
        );
    }

    #[test]
    fn centers_follow_the_footage_into_a_letterboxed_or_cropped_frame() {
        let keys = || vec![key(1.0, 2.0, Some((0.25, 0.5)))];
        // A 16:9 source in a 9:16 frame: contain shrinks it into the middle band,
        // cover keeps only the middle third of its width.
        let mut contain = keys();
        fit_to_frame(&mut contain, (1920, 1080), (1080, 1920), Fit::Contain);
        assert_eq!(contain[0].center, Some((0.25, 0.5)));
        let mut cover = keys();
        fit_to_frame(&mut cover, (1920, 1080), (1080, 1920), Fit::Cover);
        assert_eq!(cover[0].center, Some((0.0, 0.5)));
        // Same aspect: unchanged.
        let mut same = keys();
        fit_to_frame(&mut same, (1280, 720), (1920, 1080), Fit::Contain);
        assert_eq!(same[0].center, Some((0.25, 0.5)));
    }

    #[test]
    fn full_frame_changes_do_not_zoom() {
        let samples = vec![
            (1.0, Some((0.0, 0.0, 1.0, 1.0))),
            (1.1, Some((0.0, 0.0, 1.0, 1.0))),
        ];
        assert!(plan(&samples, 5.0).is_empty());
    }

    #[test]
    fn keyframes_never_overlap_and_stay_inside_the_clip() {
        let samples: Vec<_> = [1.0, 2.7, 4.4, 9.8]
            .iter()
            .map(|&t| (t, Some((0.1, 0.1, 0.15, 0.15))))
            .collect();
        let keys = plan(&samples, 10.0);
        for pair in keys.windows(2) {
            assert!(pair[1].at >= pair[0].at + pair[0].over, "{:?}", keys);
        }
        assert!(
            keys.iter().all(|k| k.at.as_secs_f64() + MOVE < 10.0),
            "{:?}",
            keys
        );
    }
}
