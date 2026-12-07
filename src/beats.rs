//! `vidcapture beats`: a song's tempo and first beat, for an audio layer's
//! `bpm` and `first_beat`.

use std::process::Command;

use crate::cli::BeatsArgs;

/// Samples a second read from ffmpeg: plenty for kicks and snares.
const RATE: u32 = 11025;
/// Samples per energy step: about 12 ms.
const HOP: usize = 128;
/// Tempos tried, in tenths of a bpm.
const TEMPOS: std::ops::RangeInclusive<u32> = 700..=1800;

/// `{"bpm", "first_beat"}` for the music's audio layer.
pub fn run(args: BeatsArgs) -> anyhow::Result<serde_json::Value> {
    if !args.source.is_file() {
        anyhow::bail!("Source file not found: {}", args.source.display());
    }
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&args.source)
        .args([
            "-vn",
            "-ac",
            "1",
            "-ar",
            &RATE.to_string(),
            "-f",
            "f32le",
            "-",
        ])
        .output()?;
    if !out.status.success() {
        anyhow::bail!(
            "ffmpeg could not read {}: {}",
            args.source.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let samples: Vec<f32> = out
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    let Some((bpm, first)) = detect(&samples, RATE) else {
        anyhow::bail!(
            "No steady beat found in {}; set the layer's bpm by ear, or use the beat sound",
            args.source.display()
        );
    };
    Ok(serde_json::json!({
        "bpm": (bpm * 10.0).round() / 10.0,
        "first_beat": (first * 1000.0).round() / 1000.0,
    }))
}

/// Tempo and the time of the first beat: the grid of beats whose onsets
/// (rises in loudness) are strongest on average, leaning toward 120 bpm
/// where half or double the tempo fits as well.
pub fn detect(samples: &[f32], rate: u32) -> Option<(f64, f64)> {
    let loudness: Vec<f64> = samples
        .chunks(HOP)
        .map(|c| (1.0 + 100.0 * c.iter().map(|&s| (s * s) as f64).sum::<f64>()).ln())
        .collect();
    let onset: Vec<f64> = (0..loudness.len())
        .map(|k| (loudness[k] - loudness[k.saturating_sub(1)]).max(0.0))
        .collect();
    let average = onset.iter().sum::<f64>() / onset.len().max(1) as f64;
    let steps = rate as f64 / HOP as f64;
    let mut best = None;
    for tenths in TEMPOS {
        let bpm = tenths as f64 / 10.0;
        let period = steps * 60.0 / bpm;
        let lean = (-0.5 * ((bpm / 120.0).log2() / 0.6).powi(2)).exp();
        for phase in 0..period.ceil() as usize {
            let hits: Vec<f64> = (0..)
                .map(|n| (phase as f64 + n as f64 * period).round() as usize)
                .take_while(|&k| k < onset.len())
                .map(|k| onset[k])
                .collect();
            if hits.len() < 4 {
                continue;
            }
            let score = (hits.iter().sum::<f64>() / hits.len() as f64 - average) * lean;
            if best.is_none_or(|(s, _, _)| score > s) {
                best = Some((score, bpm, phase as f64 / steps));
            }
        }
    }
    best.filter(|b| b.0 > 0.0)
        .map(|(_, bpm, first)| (bpm, first))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_tempo_and_first_beat_of_a_click_track() {
        // A short noise burst at 128 bpm from 0.3s, quieter hats between.
        let mut seed = 1u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as f32 / 32768.0 - 1.0
        };
        let period = 60.0 / 128.0;
        let samples: Vec<f32> = (0..RATE as usize * 20)
            .map(|i| {
                let t = i as f64 / RATE as f64 - 0.3;
                let beat = t.rem_euclid(period);
                let hat = (t + period / 2.0).rem_euclid(period);
                let kick = if t >= 0.0 { (-beat * 60.0).exp() } else { 0.0 };
                (kick + 0.2 * (-hat * 120.0).exp()) as f32 * noise()
            })
            .collect();
        let (bpm, first) = detect(&samples, RATE).unwrap();
        assert!((bpm - 128.0).abs() < 0.5, "{bpm}");
        assert!((first - 0.3).abs() < 0.03, "{first}");
        assert_eq!(detect(&vec![0.0; RATE as usize * 5], RATE), None);
    }
}
