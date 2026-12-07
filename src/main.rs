mod beats;
mod capture;
mod cli;
mod compose;
mod cut;
mod ffmpeg;
mod font;
mod input_log;
mod label;
mod output;
mod platform;
mod render;
mod terminal;
mod timeline;
mod zoom;

use std::path::PathBuf;
use std::time::Duration;

use chrono::Local;
use clap::Parser;

use capture::{CaptureSession, RealFfmpegProcess};
use cli::{Args, Command, StartArgs};
use ffmpeg::CaptureConfig;
use platform::Platform;

fn main() {
    terminal::enable_ansi();

    let args = Args::parse();

    // What zoom and beats print: alone, or under `result` with --json.
    let mut data = None;
    let mut printed = |value: serde_json::Value| {
        data = Some(value);
        vec![]
    };
    let (name, result) = match args.command {
        Command::Start(start_args) => ("start", run_capture(start_args)),
        Command::Cut(cut_args) => ("cut", cut::run(cut_args).map(|p| vec![p])),
        Command::Label(label_args) => ("label", label::run(label_args).map(|p| vec![p])),
        Command::Render(render_args) => ("render", render::run(render_args)),
        Command::Zoom(zoom_args) => ("zoom", render::run_zoom(zoom_args).map(&mut printed)),
        Command::Beats(beats_args) => ("beats", beats::run(beats_args).map(&mut printed)),
        Command::Help => {
            terminal::print_help();
            return;
        }
    };

    if let Err(e) = &result {
        terminal::print_error(&e.to_string());
    }
    if args.json {
        let mut json = json_result(name, &result, terminal::take_warnings());
        if let Some(value) = data {
            json["result"] = value;
        }
        println!("{json}");
    } else if let Some(value) = data {
        println!(
            "{}",
            serde_json::to_string_pretty(&value).expect("a value is JSON")
        );
    }
    if result.is_err() {
        std::process::exit(1);
    }
}

/// The `--json` result: what an agent needs to act on without parsing the
/// human messages on stderr.
fn json_result(
    command: &str,
    result: &anyhow::Result<Vec<PathBuf>>,
    warnings: Vec<String>,
) -> serde_json::Value {
    match result {
        Ok(output) => serde_json::json!({
            "ok": true,
            "command": command,
            "output": output.first().map(|p| p.to_string_lossy()),
            "outputs": output.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
            "warnings": warnings,
        }),
        Err(e) => serde_json::json!({
            "ok": false,
            "command": command,
            "error": e.to_string(),
            "warnings": warnings,
        }),
    }
}

fn run_capture(args: StartArgs) -> anyhow::Result<Vec<PathBuf>> {
    // Resolve output directory (creating it if -o is set), generate the
    // timestamped filename, and pick a non-colliding final path.
    let timestamp = Local::now();
    let path = output::prepare_output_path(args.output.as_deref(), &timestamp)?;

    // Find the screen and audio devices this platform records from. Only a
    // missing ffmpeg or (on Linux) a missing display stops the capture; an
    // audio source that is not there is left out, and the user is told what
    // the recording will be without before it starts.
    let devices = ffmpeg::detect_capture_devices(Platform::current())?;
    for warning in ffmpeg::capture_warnings(&devices) {
        terminal::print_warning(&warning);
    }

    // Build ffmpeg config
    let ffmpeg_config = CaptureConfig::new(path.to_string_lossy().to_string(), devices)
        .with_verbose(args.verbose)
        .with_hidden_cursor(args.log_input);

    let ffmpeg_config = match args.duration {
        Some(d) => ffmpeg_config.with_duration(d),
        None => ffmpeg_config,
    };

    let ffmpeg_config = match args.every {
        Some(e) => ffmpeg_config.with_interval(e),
        None => ffmpeg_config,
    };

    // Create and start capture session
    let process = RealFfmpegProcess::new(ffmpeg_config);
    let mut session = CaptureSession::new(Box::new(process), args.duration);
    // Keep raw mode active for the whole session. The listener's Drop
    // implementation restores the terminal even when capture returns an error.
    // Created before ffmpeg starts, so a stop signal can never orphan it.
    let key_listener = terminal::StopKeyListener::new();
    // Started just before ffmpeg, so the log's clock is ffmpeg's.
    let recorder = args
        .log_input
        .then(input_log::Recorder::start)
        .transpose()?;
    session.start()?;


    // Render the first status line. Subsequent ticks overwrite it in-place via
    // a carriage return; the line already includes the "press s to stop"
    // prompt so a separate static "Capturing..." line is no longer needed.
    terminal::print_capture_status(session.elapsed(), session.duration());

    // Poll for 's' key or duration expiry.
    loop {
        if key_listener.wait_for_stop_key(Duration::from_millis(100))? {
            // User pressed 's' - send SIGINT to ffmpeg so it can finalize MP4.
            session.stop()?;
            break;
        }
        if session.check_and_stop_if_expired()? {
            // Duration expired - ffmpeg should exit naturally, just wait.
            break;
        }
        if session.has_exited() {
            // Do not wait forever if ffmpeg failed before the user pressed 's'.
            break;
        }
        // Refresh the on-screen elapsed/remaining counter on each tick.
        terminal::print_capture_status(session.elapsed(), session.duration());
    }

    // Move to a fresh line so the final "Saved to ..." message doesn't land
    // mid-status-line when the terminal overwrites with carriage returns.
    eprintln!();

    // Wait for ffmpeg to finish and check its exit code
    session.finish()?;

    if args.every.is_some() {
        // `path` is the .mp4 base name; ffmpeg actually wrote a family of
        // files following the segment pattern. Show a shell-glob so the
        // user can copy/paste it (e.g. `ls ${Saved to ...}`).
        let display = output::segment_display_pattern(&path);
        terminal::print_saved(&display);
        Ok(vec![display])
    } else {
        terminal::print_saved(&path);
        let mut written = vec![path.clone()];
        // The video is saved either way; a failed log only loses the extras.
        match recorder.map(|r| r.finish(&path)) {
            Some(Ok(log)) => {
                eprintln!("Input log saved to {}", log.display());
                written.push(log);
            }
            Some(Err(e)) => terminal::print_warning(&format!("The input log was not saved: {e}")),
            None => {}
        }
        Ok(written)
    }
}
