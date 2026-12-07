use std::process::{Command, Output};

fn vidcapture(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vidcapture"))
        .args(args)
        .output()
        .expect("vidcapture should run")
}

fn create_test_video(path: &std::path::Path, duration_secs: u64) {
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-f", "lavfi",
            "-i", &format!("color=c=red:s=320x240:d={}", duration_secs),
            "-c:v", "libx264",
            "-preset", "ultrafast",
            "-pix_fmt", "yuv420p",
            path.to_str().unwrap(),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("ffmpeg should be available for test fixture creation");
    assert!(status.success(), "failed to create test video fixture");
}

#[test]
fn no_subcommand_shows_help() {
    let output = vidcapture(&[]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(stderr.contains("Usage: vidcapture [OPTIONS] <COMMAND>"));
    assert!(stderr.contains("Commands:"));
    assert!(stderr.contains("start"));
    assert!(stderr.contains("help"));
}

#[test]
fn start_subcommand_is_recognized() {
    let output = vidcapture(&["start", "--help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("Start capturing screen and audio"));
    assert!(stdout.contains("Usage: vidcapture start"));
}

#[test]
fn help_subcommand_describes_commands_and_flags() {
    let output = vidcapture(&["help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("COMMANDS"));
    assert!(stdout.contains("start"));
    assert!(stdout.contains("-d, --duration"));
    assert!(stdout.contains("-e, --every"));
    assert!(stdout.contains("-o, --output"));
    assert!(stdout.contains("-v, --verbose"));
}

#[test]
fn invalid_subcommand_shows_error_and_help() {
    let output = vidcapture(&["invalid"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(stderr.contains("unrecognized subcommand 'invalid'"));
    assert!(stderr.contains("Usage: vidcapture [OPTIONS] <COMMAND>"));
    assert!(stderr.contains("For more information, try '--help'."));
}

#[test]
fn cut_end_to_end_with_from_and_to() {
    let dir = std::env::temp_dir().join("vidcapture_cut_e2e_to");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 30);

    let output = dir.join("cut_out.mp4");
    let result = vidcapture(&[
        "cut",
        source.to_str().unwrap(),
        "--from", "5s",
        "--to", "10s",
        "-o", output.to_str().unwrap(),
    ]);

    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success(),
        "cut should succeed, stderr: {}",
        stderr
    );
    assert!(
        output.exists(),
        "output file should exist after successful cut"
    );
    let meta = std::fs::metadata(&output).unwrap();
    assert!(meta.len() > 0, "output file should not be empty");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cut_end_to_end_with_length() {
    let dir = std::env::temp_dir().join("vidcapture_cut_e2e_length");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 30);

    let output = dir.join("cut_out.mp4");
    let result = vidcapture(&[
        "cut",
        source.to_str().unwrap(),
        "--from", "10s",
        "--length", "1500ms",
        "-o", output.to_str().unwrap(),
    ]);

    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success(),
        "cut with --length should succeed, stderr: {}",
        stderr
    );
    assert!(output.exists(), "output file should exist");
    let meta = std::fs::metadata(&output).unwrap();
    assert!(meta.len() > 0, "output file should not be empty");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cut_range_past_end_warns_and_succeeds() {
    let dir = std::env::temp_dir().join("vidcapture_cut_e2e_past_end");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 5);

    let output = dir.join("cut_out.mp4");
    let result = vidcapture(&[
        "cut",
        source.to_str().unwrap(),
        "--from", "3s",
        "--to", "20s",
        "-o", output.to_str().unwrap(),
    ]);

    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success(),
        "cut past end should still succeed, stderr: {}",
        stderr
    );
    assert!(
        output.exists(),
        "output file should exist even when range extends past source"
    );
    assert!(
        stderr.contains("warning"),
        "should print a warning about short range, stderr: {}",
        stderr
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cut_nonexistent_source_errors() {
    let result = vidcapture(&[
        "cut",
        "/nonexistent/video.mp4",
        "--length", "5s",
    ]);
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("Source file not found"),
        "should report missing source, stderr: {}",
        stderr
    );
}

#[test]
fn cut_no_range_specified_errors() {
    let dir = std::env::temp_dir().join("vidcapture_cut_e2e_no_range");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 5);

    let result = vidcapture(&[
        "cut",
        source.to_str().unwrap(),
    ]);
    assert!(!result.status.success());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cut_help_documents_flags() {
    let output = vidcapture(&["cut", "--help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("--from"));
    assert!(stdout.contains("--to"));
    assert!(stdout.contains("--length"));
    assert!(stdout.contains("--fast"));
    assert!(stdout.contains("--output"));
}

#[test]
fn cut_success_reports_the_saved_cut_path() {
    let dir = std::env::temp_dir().join("vidcapture_cut_e2e_saved_msg");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 5);

    let output = dir.join("clip.mp4");
    let result = vidcapture(&[
        "cut",
        source.to_str().unwrap(),
        "--length",
        "1s",
        "-o",
        output.to_str().unwrap(),
    ]);

    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success(),
        "cut should succeed, stderr: {}",
        stderr
    );
    assert!(
        stderr.contains(&format!("Cut saved to {}", output.display())),
        "success message should name the cut, got: {}",
        stderr
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The short-range warning is about the cut, not about the log level: `-v`
/// must not swallow it.
#[test]
fn cut_range_past_end_warns_in_verbose_mode_too() {
    let dir = std::env::temp_dir().join("vidcapture_cut_e2e_past_end_verbose");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 5);

    let output = dir.join("cut_out.mp4");
    let result = vidcapture(&[
        "cut",
        source.to_str().unwrap(),
        "--from",
        "3s",
        "--to",
        "20s",
        "-o",
        output.to_str().unwrap(),
        "-v",
    ]);

    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success(),
        "cut past end should still succeed, stderr: {}",
        stderr
    );
    assert!(
        stderr.contains("warning"),
        "-v should not swallow the short-range warning, stderr: {}",
        stderr
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `-v` shows ffmpeg's own output; without it the run stays quiet apart from
/// vidcapture's own messages.
#[test]
fn cut_verbose_shows_ffmpeg_output_and_quiet_run_does_not() {
    let dir = std::env::temp_dir().join("vidcapture_cut_e2e_verbosity");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 5);

    let verbose = vidcapture(&[
        "cut",
        source.to_str().unwrap(),
        "--length",
        "1s",
        "-o",
        dir.join("verbose.mp4").to_str().unwrap(),
        "-v",
    ]);
    let verbose_stderr = String::from_utf8_lossy(&verbose.stderr);
    assert!(
        verbose_stderr.contains("ffmpeg version"),
        "-v should show ffmpeg output, got: {}",
        verbose_stderr
    );

    let quiet = vidcapture(&[
        "cut",
        source.to_str().unwrap(),
        "--length",
        "1s",
        "-o",
        dir.join("quiet.mp4").to_str().unwrap(),
    ]);
    let quiet_stderr = String::from_utf8_lossy(&quiet.stderr);
    assert!(
        !quiet_stderr.contains("ffmpeg version"),
        "a quiet run should not show ffmpeg output, got: {}",
        quiet_stderr
    );
    assert_eq!(
        quiet_stderr.lines().count(),
        1,
        "a quiet run should print only the saved-cut line, got: {}",
        quiet_stderr
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// An ffmpeg failure exits 1, leaves no partial file, and reports the error
/// once — `-v` already streamed ffmpeg's output, so the error message must not
/// repeat it.
#[test]
fn cut_failure_reports_the_ffmpeg_error_once_in_both_modes() {
    let dir = std::env::temp_dir().join("vidcapture_cut_e2e_failure");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // A file ffmpeg cannot decode: passes vidcapture's own source checks and
    // fails inside ffmpeg.
    let source = dir.join("broken.mp4");
    std::fs::write(&source, b"this is not a video").unwrap();

    let count_errors = |out: &Output| {
        String::from_utf8_lossy(&out.stderr)
            .matches("Invalid data found")
            .count()
    };

    let output = dir.join("cut_out.mp4");
    let quiet = vidcapture(&[
        "cut", source.to_str().unwrap(),
        "--length", "1s",
        "-o", output.to_str().unwrap(),
    ]);
    assert!(!quiet.status.success(), "a broken source should fail");
    assert!(
        !output.exists(),
        "a failed cut should leave no partial file behind"
    );

    let verbose = vidcapture(&[
        "cut", source.to_str().unwrap(),
        "--length", "1s",
        "-o", output.to_str().unwrap(),
        "-v",
    ]);
    assert!(!verbose.status.success(), "a broken source should fail under -v too");
    assert_eq!(
        count_errors(&verbose),
        count_errors(&quiet),
        "-v should not report ffmpeg's error twice, stderr: {}",
        String::from_utf8_lossy(&verbose.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `cut` shells out to ffmpeg; when it is not on PATH, say so instead of
/// leaking a bare OS error.
#[test]
fn cut_without_ffmpeg_on_path_explains_the_missing_dependency() {
    let dir = std::env::temp_dir().join("vidcapture_cut_e2e_no_ffmpeg");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 5);

    let result = Command::new(env!("CARGO_BIN_EXE_vidcapture"))
        .args(["cut", source.to_str().unwrap(), "--length", "1s"])
        .env("PATH", dir.to_str().unwrap())
        .output()
        .expect("vidcapture should run");

    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("ffmpeg not found"),
        "should name the missing dependency, got: {}",
        stderr
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Two labels on one pass: both are drawn, the source is left byte-for-byte
/// alone, and the labeled video lands where the success message says it did.
#[test]
fn label_end_to_end_with_two_labels() {
    let dir = std::env::temp_dir().join("vidcapture_label_e2e_two");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 10);
    let source_before = std::fs::read(&source).unwrap();

    let output = dir.join("labeled.mp4");
    let result = vidcapture(&[
        "label",
        source.to_str().unwrap(),
        "-l", "text=Intro,from=1s,to=4s,position=top,background=black@0.5",
        "-l", "text=Demo,from=4s,length=3s,color=#ffcc00,size=48",
        "-o", output.to_str().unwrap(),
    ]);

    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "label should succeed, stderr: {}", stderr);
    assert!(output.exists(), "labeled video should exist");
    assert!(std::fs::metadata(&output).unwrap().len() > 0);
    assert!(
        stderr.contains(&format!("Labeled video saved to {}", output.display())),
        "success message should name the labeled video, got: {}",
        stderr
    );
    assert_eq!(
        std::fs::read(&source).unwrap(),
        source_before,
        "a label pass must leave the source video untouched"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// With no -o the labeled video lands beside the source as
/// `<source-stem>_labeled.mp4`.
#[test]
fn label_without_output_writes_beside_the_source() {
    let dir = std::env::temp_dir().join("vidcapture_label_e2e_default_path");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("talk.mp4");
    create_test_video(&source, 5);

    let result = vidcapture(&[
        "label",
        source.to_str().unwrap(),
        "-l", "text=Hello,to=2s",
    ]);

    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "label should succeed, stderr: {}", stderr);
    assert!(
        dir.join("talk_labeled.mp4").exists(),
        "should write talk_labeled.mp4 beside the source, stderr: {}",
        stderr
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A label window past the end of the source draws nothing, so say so instead
/// of handing back a video that silently looks unlabeled.
#[test]
fn label_window_past_end_of_source_warns_and_succeeds() {
    let dir = std::env::temp_dir().join("vidcapture_label_e2e_past_end");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 3);

    let output = dir.join("labeled.mp4");
    let result = vidcapture(&[
        "label",
        source.to_str().unwrap(),
        "-l", "text=Never seen,from=30s,to=40s",
        "-o", output.to_str().unwrap(),
    ]);

    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success(),
        "a label past the end should still succeed, stderr: {}",
        stderr
    );
    assert!(output.exists(), "labeled video should still be written");
    assert!(
        stderr.contains("warning") && stderr.contains("never appears"),
        "should warn that the label never appears, stderr: {}",
        stderr
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A label whose window fits inside the source is not warned about.
#[test]
fn label_within_the_source_does_not_warn() {
    let dir = std::env::temp_dir().join("vidcapture_label_e2e_inside");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 5);

    let output = dir.join("labeled.mp4");
    let result = vidcapture(&[
        "label",
        source.to_str().unwrap(),
        "-l", "text=Hello,from=1s,to=3s",
        "-o", output.to_str().unwrap(),
    ]);

    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "label should succeed, stderr: {}", stderr);
    assert!(
        !stderr.contains("warning"),
        "a label inside the source should not warn, stderr: {}",
        stderr
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn label_nonexistent_source_errors() {
    let result = vidcapture(&[
        "label",
        "/nonexistent/video.mp4",
        "-l", "text=Hello,to=5s",
    ]);
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("Source file not found"),
        "should report missing source, stderr: {}",
        stderr
    );
}

#[test]
fn label_without_a_label_spec_errors() {
    let dir = std::env::temp_dir().join("vidcapture_label_e2e_no_spec");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 3);

    let result = vidcapture(&["label", source.to_str().unwrap()]);
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("--label"),
        "should name the required flag, stderr: {}",
        stderr
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// An invalid spec is rejected before ffmpeg runs, so no file is written.
#[test]
fn label_invalid_spec_errors_without_writing_anything() {
    let dir = std::env::temp_dir().join("vidcapture_label_e2e_bad_spec");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 3);

    let output = dir.join("labeled.mp4");
    let result = vidcapture(&[
        "label",
        source.to_str().unwrap(),
        "-l", "text=Hello,from=10s,to=5s",
        "-o", output.to_str().unwrap(),
    ]);

    assert!(!result.status.success());
    assert!(!output.exists(), "an invalid spec should write no file");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn label_help_documents_flags() {
    let output = vidcapture(&["label", "--help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("--label"));
    assert!(stdout.contains("--font"));
    assert!(stdout.contains("--output"));
    assert!(stdout.contains("--verbose"));
}

#[test]
fn help_subcommand_describes_the_label_command_and_spec() {
    let output = vidcapture(&["help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success());
    assert!(stdout.contains("-l, --label"));
    assert!(stdout.contains("LABEL SPEC"));
    assert!(stdout.contains("position=top|bottom"));
    assert!(stdout.contains("background=<COLOR>"));
}

/// Length of a media file in milliseconds, read with ffprobe.
fn media_length_ms(path: &std::path::Path) -> u64 {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe should run");
    let secs: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
    (secs * 1000.0).round() as u64
}

/// One timeline exercising every layer kind renders to a video of the
/// timeline's length, with both streams, beside the timeline file.
#[test]
fn render_end_to_end_with_every_layer() {
    let dir = std::env::temp_dir().join("vidcapture_render_e2e_every_layer");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    create_test_video(&dir.join("demo.mp4"), 4);
    std::fs::write(
        dir.join("trailer.json"),
        r##"{
          "size": "320x240",
          "clips": [
            {"color": "#000000", "length": "1s"},
            {"source": "demo.mp4", "from": "1s", "to": "3s",
             "zoom": [{"at": "0.2s", "scale": 2, "center": [0.3, 0.3]}],
             "transition": {"type": "fade", "length": "0.5s"}}
          ],
          "text": [
            {"text": "Hello {world}", "preset": "hero", "animate": "typewriter", "length": 1},
            {"text": "Lower", "preset": "lower-third", "animate": "slide-left", "from": 1}
          ],
          "bars": [{"position": "bottom", "from": 1, "animate": "slide"}],
          "audio": [{"sfx": "riser", "length": 1, "duck": true}, {"sfx": "hit", "at": 1}],
          "effects": [{"type": "glitch", "from": 1, "length": 0.2}, {"type": "shake", "from": 2}]
        }"##,
    )
    .unwrap();

    let result = vidcapture(&["render", dir.join("trailer.json").to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "render should succeed, stderr: {}", stderr);

    let output = dir.join("trailer.mp4");
    assert!(stderr.contains(&format!("Rendered 2.5s to {}", output.display())), "{}", stderr);
    let length = media_length_ms(&output);
    assert!((2450..=2600).contains(&length), "rendered length {}ms", length);

    let _ = std::fs::remove_dir_all(&dir);
}

/// A speed ramp, a `beat` bed and cued sounds render together, and `beats`
/// reads the tempo back from the result.
#[test]
fn render_ramp_and_beat_then_measure_it() {
    let dir = std::env::temp_dir().join("vidcapture_render_e2e_beats");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    create_test_video(&dir.join("demo.mp4"), 6);
    std::fs::write(
        dir.join("trailer.json"),
        r##"{
          "size": "320x240",
          "snap_to_beats": true,
          "clips": [
            {"source": "demo.mp4", "from": 0, "to": 6, "speed": [{"at": 1, "rate": 4}, {"at": 5, "rate": 1}]},
            {"color": "#000000", "length": 2.9}
          ],
          "text": [{"text": "Pop", "animate": "pop", "from": 1.1, "length": 1.5, "sfx": "auto"}],
          "effects": [{"type": "shake", "from": 3, "length": 0.5, "sfx": "auto"}],
          "audio": [{"sfx": "beat", "bpm": 100, "volume": 0.8}]
        }"##,
    )
    .unwrap();
    let timeline = dir.join("trailer.json");
    let check = vidcapture(&["render", timeline.to_str().unwrap(), "--check"]);
    let report: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    // A beat every 0.6s: the cut at 3s is on one; the pop's text and its
    // sound move from 1.1s to 1.2s.
    assert_eq!(report["snapped"][0]["path"], "text[0].from", "{report}");
    assert_eq!(report["snapped"][0]["to"], "1.200s", "{report}");
    assert_eq!(report["snapped"][1]["path"], "text[0].sfx.at", "{report}");
    assert_eq!(report["snapped"].as_array().unwrap().len(), 2, "{report}");

    let result = vidcapture(&["render", timeline.to_str().unwrap()]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let output = dir.join("trailer.mp4");
    let length = media_length_ms(&output);
    assert!(
        (5850..=6000).contains(&length),
        "rendered length {}ms",
        length
    );
    let beats = vidcapture(&["beats", output.to_str().unwrap()]);
    let found: serde_json::Value = serde_json::from_slice(&beats.stdout).unwrap();
    let bpm = found["bpm"].as_f64().unwrap();
    assert!((bpm - 100.0).abs() < 0.6, "{found}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// `--check` draws the timeline once to judge what text sits on and the
/// first frame.
#[test]
fn render_check_flags_low_contrast_and_a_flat_first_frame() {
    let dir = std::env::temp_dir().join("vidcapture_render_e2e_picture_check");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    create_test_video(&dir.join("red.mp4"), 2);
    std::fs::write(
        dir.join("trailer.json"),
        r##"{
          "size": "320x240",
          "clips": [{"source": "red.mp4"}, {"color": "#ffffff", "length": 3}],
          "text": [
            {"text": "White", "position": "center", "from": 2, "length": 1.5},
            {"text": "Dark", "position": "top", "color": "#111111", "from": 3.5, "length": 1.5},
            {"text": "Gone", "position": "bottom", "offset": [0, 0.3], "from": 0.2, "length": 1.5}
          ]
        }"##,
    )
    .unwrap();
    let check = vidcapture(&[
        "render",
        dir.join("trailer.json").to_str().unwrap(),
        "--check",
    ]);
    let report: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let codes: Vec<(String, String)> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            (
                w["code"].as_str().unwrap().into(),
                w["path"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert_eq!(
        codes,
        vec![
            ("outside_safe_zone".to_string(), "text[2]".to_string()),
            ("flat_first_frame".to_string(), "clips[0]".to_string()),
            ("low_contrast".to_string(), "text[0]".to_string())
        ],
        "{report}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A transition after a cut renders: the joined clips keep one timebase.
#[test]
fn render_transition_after_a_cut() {
    let dir = std::env::temp_dir().join("vidcapture_render_e2e_transition_after_cut");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let timeline = dir.join("cuts.json");
    std::fs::write(
        &timeline,
        r##"{"size":"320x180","clips":[{"color":"#000000","length":1},{"color":"#ff0000","length":1},{"color":"#00ff00","length":1,"transition":{"type":"fade","length":0.5}}]}"##,
    )
    .unwrap();

    let result = vidcapture(&["render", timeline.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "render should succeed, stderr: {}", stderr);
    let length = media_length_ms(&dir.join("cuts.mp4"));
    assert!((2450..=2600).contains(&length), "rendered length {}ms", length);

    let _ = std::fs::remove_dir_all(&dir);
}

/// A sped-up clip renders its source range in a fraction of the time, with
/// its sound kept in step.
#[test]
fn render_speed_plays_a_range_faster() {
    let dir = std::env::temp_dir().join("vidcapture_render_e2e_speed");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let status = Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:d=4", "-f", "lavfi", "-i", "sine=d=4"])
        .args(["-c:v", "libx264", "-c:a", "aac", "-shortest"])
        .arg(dir.join("typing.mp4"))
        .status()
        .unwrap();
    assert!(status.success());
    let timeline = dir.join("fast.json");
    std::fs::write(
        &timeline,
        r##"{"size":"320x180","clips":[{"source":"typing.mp4","speed":2}]}"##,
    )
    .unwrap();

    let result = vidcapture(&["render", timeline.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "render should succeed, stderr: {}", stderr);
    let length = media_length_ms(&dir.join("fast.mp4"));
    assert!((1950..=2100).contains(&length), "rendered length {}ms", length);

    let _ = std::fs::remove_dir_all(&dir);
}

/// --variants renders one file per size, each with the extra outputs asked for.
#[test]
fn render_variants_write_every_size_and_extra() {
    let dir = std::env::temp_dir().join("vidcapture_render_e2e_variants");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let timeline = dir.join("promo.json");
    std::fs::write(
        &timeline,
        r##"{"size":"320x180","clips":[{"color":"#204080","length":1}]}"##,
    )
    .unwrap();

    let result = vidcapture(&[
        "render", timeline.to_str().unwrap(), "--variants", "320x180,180x320",
        "--web", "--gif", "--webm", "--poster", "0.5s",
    ]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "render should succeed, stderr: {}", stderr);
    for size in ["320x180", "180x320"] {
        for extension in ["mp4", "web.mp4", "gif", "webm", "poster.png"] {
            let file = dir.join(format!("promo_{size}.{extension}"));
            assert!(file.is_file(), "missing {}", file.display());
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// --check prints a JSON report naming every problem's path, and fails.
#[test]
fn render_check_reports_problems_as_json() {
    let dir = std::env::temp_dir().join("vidcapture_render_e2e_check");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let timeline = dir.join("bad.json");
    std::fs::write(
        &timeline,
        r##"{"clips":[{"color":"#000000","length":2}],"text":[{"text":"x","preset":"giant"}],"audio":[{"sfx":"whoosh","at":5}]}"##,
    )
    .unwrap();

    let result = vidcapture(&["render", timeline.to_str().unwrap(), "--check"]);
    assert!(!result.status.success());
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).expect("stdout is JSON");
    assert_eq!(report["ok"], false);
    let paths: Vec<&str> = report["errors"].as_array().unwrap().iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(paths, vec!["text[0].preset", "audio[0].at"]);
    assert!(!dir.join("bad.mp4").exists(), "--check must not render");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn render_schema_prints_json_schema() {
    let result = vidcapture(&["render", "--schema"]);
    assert!(result.status.success());
    let schema: serde_json::Value = serde_json::from_slice(&result.stdout).expect("schema is JSON");
    assert_eq!(schema["required"][0], "clips");
}

/// `zoom` follows a moving square and prints keyframes centered on it.
#[test]
fn zoom_prints_keyframes_that_follow_activity() {
    let dir = std::env::temp_dir().join("vidcapture_zoom_e2e_follow");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("activity.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-y", "-f", "lavfi", "-i", "color=c=white:s=320x180:d=5",
            "-f", "lavfi", "-i", "color=c=black:s=8x8",
            "-filter_complex", "[0][1]overlay=x='if(between(t,2,3),40+20*(t-2),40)':y=130:shortest=1",
            "-c:v", "libx264", "-pix_fmt", "yuv420p", source.to_str().unwrap(),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());

    let result = vidcapture(&["zoom", source.to_str().unwrap()]);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let keys: serde_json::Value = serde_json::from_slice(&result.stdout).expect("stdout is JSON");
    let center = &keys[0]["center"];
    assert!(center[0].as_f64().unwrap() < 0.5 && center[1].as_f64().unwrap() > 0.5, "{}", keys);

    let _ = std::fs::remove_dir_all(&dir);
}

/// The last line of stdout under `--json`, parsed.
fn json_result(output: &Output) -> serde_json::Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().last().expect("--json should print a result");
    serde_json::from_str(line).expect("the result should be JSON")
}

#[test]
fn json_reports_the_written_file_and_warnings() {
    let dir = std::env::temp_dir().join("vidcapture_json_label_past_end");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let source = dir.join("source.mp4");
    create_test_video(&source, 1);
    let output = dir.join("labeled.mp4");

    let result = vidcapture(&[
        "label",
        source.to_str().unwrap(),
        "-l", "text=Never seen,from=30s,to=40s",
        "-o", output.to_str().unwrap(),
        "--json",
    ]);

    assert!(result.status.success());
    let json = json_result(&result);
    assert_eq!(json["ok"], true);
    assert_eq!(json["command"], "label");
    assert_eq!(json["output"], output.to_str().unwrap());
    assert!(json["warnings"][0].as_str().unwrap().contains("never appears"));
    // Not a terminal: no color escapes for an agent to strip.
    assert!(!String::from_utf8_lossy(&result.stderr).contains('\x1b'));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn json_reports_a_failure_with_exit_code_one() {
    let result = vidcapture(&["cut", "/nonexistent/video.mp4", "--length", "5s", "--json"]);

    assert_eq!(result.status.code(), Some(1));
    let json = json_result(&result);
    assert_eq!(json["ok"], false);
    assert_eq!(json["command"], "cut");
    assert!(json["error"].as_str().unwrap().contains("Source file not found"));
}
