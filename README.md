# vidcapture

[![Crates.io](https://img.shields.io/crates/v/vidcapture.svg)](https://crates.io/crates/vidcapture)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey.svg)](#requirements)

**Website:** <https://vidcapture.elvisbrevi.cl>

Record your screen and audio from the terminal. Stop it with one key. Cut a
precise range out of the result, and caption it, without opening an editor.

```
$ vidcapture start
Capturing [12s elapsed], press s to stop.
Saved to vidcapture_2026-08-27_21-40-03.mp4

$ vidcapture cut vidcapture_2026-08-27_21-40-03.mp4 --from 3s --to 9s
Cut saved to vidcapture_2026-08-27_21-40-03_cut.mp4

$ vidcapture label talk.mp4 -l "text=Setting up,from=1m32s,to=2m"
Labeled video saved to talk_labeled.mp4
```

No GUI, no project files, no export dialog — one binary that shells out to
`ffmpeg` and gets out of the way.

## Features

- **`start`** — records the full screen plus system audio and microphone,
  mixed into one track, as H.264/AAC MP4, on macOS, Linux, and Windows.
  System audio is optional: without a loopback device, `start` records the
  screen and microphone, and says so before it begins.
- **Stop on demand or on a timer** — press `s` to stop, or set `-d 30s` /
  `-d 2m` to stop automatically.
- **Interval mode** (`-e 10s`) — splits a long recording into seamless,
  independently playable segments as it goes, so a crash only costs the
  current segment.
- **`cut`** — pulls a millisecond-precise range out of any existing video
  into a new file. The source is opened read-only and never modified.
  Re-encodes by default for a frame-accurate start; `--fast` stream-copies
  for a near-instant, keyframe-aligned cut.
- **`label`** — draws timed text onto any existing video: each label appears
  for the span you give it and disappears again. Repeat `-l` for as many
  labels as you need. A label needs only its text and its window — it comes
  out white on a translucent band, readable over whatever is behind it — and
  takes a position (top or bottom), color, size, and band color when the
  default doesn't fit. The source is never modified.
- **One timespec format everywhere** — `10s`, `1500ms`, `1h30m10s`, or
  `00:01:30.500`, accepted by every time-valued flag and label spec key.
- **No lingering partial files** — a failed capture or cut cleans up after
  itself.

## Requirements

[ffmpeg](https://ffmpeg.org) is the only requirement. A loopback device for
system audio is optional; without one, `start` records the screen and
microphone and warns that system audio is missing. **`cut` and `label` need
only ffmpeg**: no audio devices, no screen-recording permission.

| | macOS | Linux | Windows |
| --- | --- | --- | --- |
| Install ffmpeg | `brew install ffmpeg` (for `label`: see below) | `sudo apt install ffmpeg` (or your distro's package) | `winget install Gyan.FFmpeg` |
| Screen | `avfoundation` | `x11grab` on `$DISPLAY` (X11) | `gdigrab` |
| Microphone | detected automatically | the default PulseAudio/PipeWire input | detected automatically |
| System audio (optional) | [BlackHole 2ch](https://github.com/ExistentialAudio/BlackHole) + a Multi-Output Device | works out of the box: the default output's monitor | enable Stereo Mix, or install a virtual loopback |
| Check what ffmpeg sees | `ffmpeg -f avfoundation -list_devices true -i ""` | `ffmpeg -sources pulse` | `ffmpeg -list_devices true -f dshow -i dummy` |

`vidcapture help` prints the setup steps for the platform you run it on.

- **macOS** — `label` needs the `drawtext` filter, which Homebrew's default
  `ffmpeg` lacks: run `brew install ffmpeg-full`, then
  `export PATH="$(brew --prefix ffmpeg-full)/bin:$PATH"` so vidcapture uses
  that build. For system audio, `brew install blackhole-2ch`, then do the
  one-time Multi-Output Device setup in Audio MIDI Setup.
- **Linux** — `start` records X11. Under a Wayland session `x11grab` sees
  only XWayland windows, so vidcapture warns you; log in to an X11 session
  (e.g. "GNOME on Xorg") to record the whole screen. Audio needs nothing
  extra: PulseAudio and PipeWire both monitor every output.
- **Windows** — for system audio, run `mmsys.cpl`, open the Recording tab,
  show disabled devices, and enable "Stereo Mix". If your driver has none,
  install a virtual loopback device such as screen-capture-recorder's
  `virtual-audio-capturer`. `label` draws with Arial unless `--font` says
  otherwise.

## Install

```
cargo install vidcapture
```

Or build from source:

```
git clone https://github.com/elvisbrevi/vidcapture
cd vidcapture
cargo install --path .
```

Re-running either command upgrades an existing install in place.

## Usage

```
vidcapture start                      # record until you press 's'
vidcapture start -d 30s               # stop automatically after 30 seconds
vidcapture start -e 10s               # split into 10-second segments
vidcapture start -o ./recordings/     # save into ./recordings/

vidcapture cut talk.mp4 --length 5s               # first 5 seconds
vidcapture cut talk.mp4 --from 10s --to 25s       # 10s through 25s
vidcapture cut talk.mp4 --from 1m --length 1500ms --fast   # instant, no re-encode

# One label across the bottom, from 1m32s to 2m:
vidcapture label talk.mp4 -l "text=Setting up,from=1m32s,to=2m"

# Several labels in one pass, restyled where the default doesn't fit:
vidcapture label talk.mp4 \
    -l "text=Intro,from=0s,to=1m32s,position=top" \
    -l "text=Setting up,from=1m32s,to=2m" \
    -l "text=Live demo,from=2m,length=90s,color=#ffcc00,size=48,background=black@0.7"
```

### Label specs

Each `-l` takes one label as comma-separated `key=value` pairs:

| Key | Meaning | Default |
| --- | --- | --- |
| `text` | The text to draw. **Required.** | — |
| `from` | When the label appears. | `0s` |
| `to` | When it disappears. Use this *or* `length`. | — |
| `length` | How long it stays up. Use this *or* `to`. | — |
| `position` | `top` or `bottom`. | `bottom` |
| `color` | Text color. | `white` |
| `size` | Font size in pixels. | `32` |
| `background` | Color of the band behind the text, or `none`. | `black@0.5` |

Only `text` and one end of the window are required. Everything else has a
default chosen to be readable over footage you haven't seen: white text at
32px on a translucent black band. Set `background=none` if you'd rather the
text sat directly on the video.

Times take any timespec (`92s`, `1m32s`, `00:01:32`). Colors are ffmpeg
names or `#RRGGBB`, with an optional alpha suffix: `white`, `#ffcc00`,
`black@0.5`. To put a literal comma in a label's text, write `\,`.

The labeled video is written beside the source as `talk_labeled.mp4` unless
`-o` says otherwise; `talk.mp4` itself is never modified. Labels are drawn
into the pixels, so re-labeling means going back to the source.

Every flag, the full timespec grammar, and your platform's setup instructions
are in `vidcapture help`.

## For AI agents

vidcapture is built to be driven by an agent from a user's request ("record
30 seconds and caption the intro"):

- **`--json`** on `start`, `cut`, and `label` prints one result object on stdout:
  `{"ok": true, "command": "cut", "output": "talk_cut.mp4", "warnings": []}`,
  or `{"ok": false, ..., "error": "..."}` with exit code 1. Usage errors exit 2.
- **Stop without a keyboard** — write `s` to `start`'s stdin, or on macOS and
  Linux send it `SIGINT`/`SIGTERM`. Either way ffmpeg finalizes a playable MP4
  and the result is printed.
- **Plain output** — outside a terminal there are no colors and no live
  status line.
- **Usage skill** — [`.agents/skills/vidcapture/SKILL.md`](.agents/skills/vidcapture/SKILL.md)
  teaches an agent which command fits which need and how to read the result.
  A release build (`cargo install`, `cargo build --release`) installs it to
  `~/.agents/skills/vidcapture/` (Codex, OpenCode) and
  `~/.claude/skills/vidcapture/` (Claude Code). Set
  `VIDCAPTURE_SKIP_SKILL_INSTALL=1` to skip that. See `build.rs`.

Working on vidcapture itself? The development skill is
[`.agents/skills/vidcapture-dev/SKILL.md`](.agents/skills/vidcapture-dev/SKILL.md)
(also at `.claude/skills/vidcapture-dev/`).

## Design docs

- [`PRD.md`](PRD.md) — product spec and implementation decisions
- [`CONTEXT.md`](CONTEXT.md) — domain vocabulary
- [`docs/adr/`](docs/adr) — architecture decision records
- [`landing/`](landing) — source of the website, deployed to Cloudflare Pages

## License

[MIT](LICENSE)
