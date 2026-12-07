# vidcapture

[![Crates.io](https://img.shields.io/crates/v/vidcapture.svg)](https://crates.io/crates/vidcapture)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey.svg)](#requirements)

**Website:** <https://vidcapture.elvisbrevi.cl>

Record your screen and audio from the terminal. Stop it with one key. Cut a
precise range out of the result, caption it, and turn it into a launch trailer,
without opening an editor.

[![The vidcapture 0.14 trailer, rendered by `vidcapture render`](landing/trailer/trailer.gif)](https://vidcapture.elvisbrevi.cl/#render)

*Made with vidcapture itself: recorded with `start --log-input`, rendered
from [one timeline](landing/trailer/trailer.json). Click it for the full
video with sound.*

```
$ vidcapture start
Capturing [12s elapsed], press s to stop.
Saved to vidcapture_2026-08-27_21-40-03.mp4

$ vidcapture cut vidcapture_2026-08-27_21-40-03.mp4 --from 3s --to 9s
Cut saved to vidcapture_2026-08-27_21-40-03_cut.mp4

$ vidcapture label talk.mp4 -l "text=Setting up,from=1m32s,to=2m"
Labeled video saved to talk_labeled.mp4

$ vidcapture render trailer.json
Rendered 24.0s to trailer.mp4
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
- **`render`** — turns a JSON timeline into a launch-trailer style video in
  one ffmpeg pass: clips with transitions, styled and animated text
  (pop, typewriter, glitch, slide…), color bars, music placed anywhere with
  fades and automatic ducking, built-in sound effects (whoosh, hit, boom,
  riser, pop, typing, glitch, a beat…) that can snap to the music's beat,
  eased zoom keyframes, and timed effects (glitch, flash,
  shake, vignette, grain, zoom-punch, light leak, spotlight, color grade…). Written to be authored by an AI agent: `--check`
  reports every problem as JSON, `--preview` renders a fast draft with a
  contact sheet, `--schema` prints every field. See [Trailers](#trailers).
- **`zoom`** — Screen Studio–style auto-zoom: finds where a recording's
  activity is (cursor, typing) and prints zoom keyframes that follow it. Or
  write `"zoom": "auto"` on a clip.
- **`beats`** — prints a song's tempo and first beat, for the timeline's
  `bpm` and `first_beat`.
- **One timespec format everywhere** — `10s`, `1500ms`, `1h30m10s`, or
  `00:01:30.500`, accepted by every time-valued flag and label spec key.
- **No lingering partial files** — a failed capture or cut cleans up after
  itself.

## Requirements

[ffmpeg](https://ffmpeg.org) is the only requirement. A loopback device for
system audio is optional; without one, `start` records the screen and
microphone and warns that system audio is missing. **`cut`, `label`, `render`, and
`zoom` need only ffmpeg**: no audio devices, no screen-recording permission.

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

### Trailers

`vidcapture render` reads a timeline: clips played in order, plus text,
bars, audio layers, and effects placed on the rendered video's clock.

```json
{
  "size": "1920x1080",
  "clips": [
    { "color": "#0b0b0f", "length": "2s" },
    { "source": "demo.mp4", "from": "12s", "to": "20s", "volume": 0.3,
      "zoom": [ { "at": "1s", "scale": 1.8, "center": [0.7, 0.3] },
                { "at": "5s", "scale": 1 } ],
      "transition": { "type": "fadeblack", "length": "400ms" } }
  ],
  "text": [
    { "text": "INTRODUCING", "from": 0.2, "to": 1.9, "preset": "kicker", "animate": "typewriter" },
    { "text": "Trailers", "from": 0.6, "to": 1.9, "preset": "hero", "animate": "pop" },
    { "text": "Zoom in, zoom out", "from": 3, "length": 2.5, "preset": "lower-third", "animate": "slide-left" }
  ],
  "bars": [
    { "position": "top", "height": 90, "color": "#000000", "from": 2 },
    { "position": "bottom", "height": 90, "color": "#000000", "from": 2 }
  ],
  "audio": [
    { "source": "music.mp3", "fade_in": "1s", "fade_out": "1s", "duck": true },
    { "sfx": "riser", "at": 0.2, "length": 1.4 },
    { "sfx": "hit", "at": 0.6 },
    { "sfx": "whoosh", "at": 1.7 }
  ],
  "effects": [ { "type": "glitch", "from": 1.8, "length": 0.25 } ]
}
```

```
vidcapture render trailer.json --check     # JSON report with errors and warnings, renders nothing
vidcapture render trailer.json --preview   # trailer_preview.mp4 + .png contact sheet
vidcapture render trailer.json             # trailer.mp4
vidcapture render trailer.json --web --gif --webm --poster 2.2s
                                           # + trailer.web.mp4 (≤720p), .gif, .webm, .poster.png
vidcapture render trailer.json --variants 1920x1080,1080x1920,1080x1080
                                           # trailer_1920x1080.mp4, trailer_1080x1920.mp4, …
vidcapture render --schema                 # every field, as JSON Schema
vidcapture zoom demo.mp4 --from 12s --to 20s   # auto-zoom keyframes to paste
vidcapture beats music.mp3                 # {"bpm": 128, "first_beat": 0.42}
```

- **Clips**: a video (`source`, `from`, `to`/`length`), an image, or a
  `color` card. `fit` is `contain` (letterbox) or `cover`. `speed` (0.5–8)
  plays a video clip faster or slower, e.g. 3 to skim through typing; a list
  such as `[{"at": 1, "rate": 4}, {"at": 5, "rate": 1}]` changes it from
  those source seconds on, sound included. A clip's
  `transition` (fade, fadeblack, wipeleft, slideup, circleopen, pixelize,
  zoomin, …) overlaps it with the clip before.
- **Product frame**: `"frame": "window"` (or `{ "padding": 0.08, "radius":
  18, "shadow": { "blur": 60, "opacity": 0.5, "offset": [0, 24] }, "border":
  "#ffffff@0.12", "titlebar": "macos" }`) shows every video and image clip in
  a window with rounded corners and a shadow; a clip's `"frame": "none"`
  opts out. `background` takes a color or `{ "gradient": ["#1e1b2e",
  "#3b1f4a"], "angle": 135 }`, `{ "aurora": [...] }` (slowly turning), or
  `{ "image": "bg.png" }`. Zoom moves window and background together.
- **Times tied to clips**: give a clip an `id` and place anything on it:
  `"from": "chat.start+0.3"`, `"to": "chat.end"`, `"at": "end-1s"`. A clip
  starts and ends in the middle of its transitions, so texts on consecutive
  clips meet without overlapping. `--check` lists each clip's start and end.
- **Text presets**: `hero`, `title`, `subtitle`, `lower-third`, `caption`,
  `kicker`, `split` (kicker + hero in one item), `stat` (number + label),
  `badge`. **Animations**: `fade`, `pop`, `slide-up`, `slide-left`,
  `typewriter`, `glitch`, `focus`, `zoom-out`, `words`, `mask-reveal`,
  `counter`, `chars-up`, `ticker`, `none`, and an independent `exit` (`fade`, `slide-down`,
  `slide-left`, `pop`, `blur`, `none`). Style each text with `font`,
  `weight`, `case`, `letter_spacing`, `line_height`, `stroke`, `shadow`,
  `highlight` (for `**words**`), `offset`, `position`, `color`, `accent`,
  `size`. Load font files with the timeline's `fonts`; with the text's font
  there, boxed presets take a `radius` (a pill badge) and `marker` sweeps a
  stroke under the `**words**`. Texts at the top or
  bottom move clear of the bars by themselves.
- **Audio**: files or built-in `sfx` (`whoosh`, `swoosh-reverse`, `hit`,
  `boom`, `riser`, `rise-short`, `click`, `pop`, `glitch`, `typing`, and
  `beat`, a kick and hi-hat bed at a `bpm`) at any `at`, with `volume`,
  `fade_in`, `fade_out`, `loop`. `duck: true` lowers a layer (music) whenever
  any other sound plays. `"sfx": "auto"` on a text or effect adds the sound
  that goes with it (pop, typing, glitch, whoosh; hit on zoom-punch, boom on
  shake). Give the music its `bpm` and `first_beat` (from `vidcapture
  beats`) and `"snap_to_beats": true` moves cuts and starts within a quarter
  beat onto the beat; `--check` lists each move.
- **Checks**: besides errors, `--check` warns about texts too short to read,
  overlapping, outside the central 90% of the frame or running into a bar,
  and, from one quick draw of the timeline, text with too little contrast
  against the picture behind it and a flat first frame.
- **Zoom**: keyframes measured from the clip's start, each easing (`smooth`,
  `linear`, `snap`) to a `scale` and `center`; or `"zoom": "auto"`.
  `{"auto": true, "fallback": "center-of-change"}` zooms slowly (1 → 1.15)
  toward what changed when the footage has no small activity to follow.
- **Cursor**: record with `vidcapture start --log-input` (X11 and macOS) to
  also write `<name>.input.json`: the pointer path, clicks, and the *times*
  of key presses (never which keys). `render` then redraws a larger, smoothed
  cursor with a ripple on each click (`"cursor": "hide-idle"` fades it out at
  rest, `"none"` skips it), and `"zoom": "auto"` zooms on clicks and typing.
  `input_offset` shifts the log if clicks look early or late.
- **Effects**: `glitch`, `shake`, `flash`, `vignette`, `grain`, `blur`,
  `mono`, `zoom-punch`, `chromatic`, `light-leak`, `motion-blur`,
  `color-grade` (`preset` or a `.cube` `lut`) and `spotlight` (a lit
  `rect`), each with `strength` (0–1), `fade_in` and `fade_out`.
- **Bars**: a color or a two-color gradient that fades into the picture,
  `animate` `slide` (with `direction` and `over`) or `close`, and an
  `accent` line. Texts with `position: "bar-top"`/`"bar-bottom"` sit
  centered in the bar.

[`examples/launch`](examples/launch) is a framed launch trailer built from a
9-second recording: `vidcapture render examples/launch/trailer.json`. The
website's trailer and this README's GIF come from
[`landing/trailer`](landing/trailer) ([how to re-render](landing/README.md)).

Text needs ffmpeg with libass (Homebrew's `ffmpeg-full` on macOS, as for
`label`). The renderer's design is in
[ADR 0005](docs/adr/0005-render-trailers-from-a-timeline.md).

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

- **`--json`** on `start`, `cut`, `label`, `render`, `zoom` and `beats` prints one result object on stdout:
  `{"ok": true, "command": "cut", "output": "talk_cut.mp4", "outputs": ["talk_cut.mp4"], "warnings": []}`,
  or `{"ok": false, ..., "error": "..."}` with exit code 1. Usage errors exit 2.
  `outputs` lists every file written (a render with `--variants`, `--web`,
  `--gif`, `--webm` or `--poster` writes several); `output` is the first.
  `zoom` and `beats` put their keyframes or tempo under `result`.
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

**Trailers** — [`.agents/skills/vidcapture-trailer/SKILL.md`](.agents/skills/vidcapture-trailer/SKILL.md)
teaches an agent to turn "make a launch trailer from these clips" into a
timeline and render it with `vidcapture render`. A release build installs it
beside the usage skill.

## Design docs

- [`PRD.md`](PRD.md) — product spec and implementation decisions
- [`CONTEXT.md`](CONTEXT.md) — domain vocabulary
- [`docs/adr/`](docs/adr) — architecture decision records
- [`landing/`](landing) — source of the website, deployed to Cloudflare Workers

## License

[MIT](LICENSE)
