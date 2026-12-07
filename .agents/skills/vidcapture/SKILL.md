---
name: vidcapture
description: Use when the user wants to record their screen (with system audio and microphone), cut a range out of a video, or put timed text captions on a video, from the command line with the `vidcapture` CLI.
---

# Use vidcapture

`vidcapture` records the screen and audio, cuts a precise range out of a
video, and draws timed text labels onto a video. It shells out to `ffmpeg`.
Never modifies the source video: `cut` and `label` always write a new file.

## Map the user's need to a command

| The user wants to… | Run |
| --- | --- |
| record the screen for a known time | `vidcapture start -d <TIME> -o <DIR> --json` |
| record until they say stop | `vidcapture start -o <DIR> --json` in the background, stop it later (see below) |
| record a long session safely in pieces | add `-e <TIME>`: one playable MP4 per interval |
| keep only part of a video | `vidcapture cut <FILE> --from <TIME> --to <TIME> --json` (or `--length <TIME>`) |
| trim fast, keyframe precision is fine | add `--fast` to `cut` |
| caption moments of a video | `vidcapture label <FILE> -l "<SPEC>" [-l "<SPEC>" …] --json` |
| make a trailer, teaser, or promo | `vidcapture render <TIMELINE.json> --json`: follow the `vidcapture-trailer` skill |
| time cuts to a song | `vidcapture beats <MUSIC>` prints `{"bpm", "first_beat"}` for the timeline's audio layer |

Always pass `--json`. Chain commands by feeding the `output` of one result
into the next (record, then cut, then label).

## Read the result

With `--json`, the last line on stdout is one object:

```json
{"ok": true, "command": "cut", "output": "talk_cut.mp4", "outputs": ["talk_cut.mp4"], "warnings": []}
{"ok": false, "command": "cut", "error": "Source file not found: talk.mp4", "warnings": []}
```

- Exit code `0` with `ok: true`: `output` is the file written. For
  `start -e`, it is a glob (`…_seg*.mp4`) matching every segment.
  `outputs` lists every file written; `render` writes several with
  `--variants 1920x1080,1080x1920`, `--web`, `--gif`, `--webm` or
  `--poster <TIME>`, and `output` is the first of them. `zoom` and `beats`
  give their keyframes or `{"bpm", "first_beat"}` under `result`.
- Exit code `1` with `ok: false`: `error` says what went wrong and how to fix
  it (e.g. the command that installs ffmpeg). Nothing partial is left behind;
  a `render` that already finished some of its files keeps them and names
  them in `error`, so rerun only what failed.
- Exit code `2`: the arguments were invalid. clap's message is on stderr and
  stdout has no JSON. Fix the arguments; do not retry unchanged.
- `warnings` are not failures, but tell the user about them: a cut range past
  the end of the video, a label that never appears, audio that is not
  recorded.

Human-readable messages go to stderr; ignore them when you have the JSON.

## Times

Every time value takes a timespec: `10s`, `1500ms`, `1.5s`, `2m`, `1h30m10s`,
or a timestamp `00:01:30.500` / `01:30`. Offsets count from the start of the
video. To work from the end of a video ("the last 10 seconds"), get its
length first:

```
ffprobe -v error -show_entries format=duration -of csv=p=0 talk.mp4
```

## Record

`start` records the whole screen plus system audio and microphone, mixed, as
H.264/AAC MP4 named `vidcapture_<YYYY-MM-DD_HH-MM-SS>.mp4` in `-o` (default:
the current directory; created if missing; never overwrites).

- With `-d`, it stops by itself. Prefer this whenever the user gives a time.
- Without `-d`, it records until stopped. You have no keyboard, so start it in
  the background and stop it with either:
  - `s` on its stdin: `(… ; echo s) | vidcapture start --json`, or keep a pipe
    open and write `s` when the user says stop. End of stdin does not stop it.
  - on macOS/Linux, `kill -INT <pid>` or `kill -TERM <pid>` (the vidcapture
    pid). Never `kill -9`: the MP4 would be left without its trailer.
  It then finalizes the file and prints its result.
- Recording needs a screen-recording permission on macOS and an X11 display
  on Linux. Warnings before recording say which audio is missing; system
  audio needs a loopback device (`vidcapture help` prints the setup for this
  platform). Relay that to the user rather than retrying.
- When the recording will become a demo or trailer, add `--log-input` (X11
  and macOS; not with `-e`). It also writes `<name>.input.json` beside the
  video, listed in `outputs`: the pointer path, clicks, and the times of key
  presses (never which keys). `render` uses it to redraw the cursor and zoom
  on clicks. On X11 the recording then has no cursor of its own.

## Cut

`vidcapture cut <FILE> [--from T] (--to T | --length T) [-o PATH] [--fast]`

- `--from` defaults to `0s`. Give exactly one of `--to` and `--length`.
- Default output: `<name>_cut.mp4` beside the source. `-o` takes a file or a
  directory.
- Re-encodes for a frame-accurate start. `--fast` copies streams: near
  instant, but starts on the nearest keyframe.

## Label

`vidcapture label <FILE> -l "<SPEC>" [-l "<SPEC>" …] [--font PATH] [-o PATH]`

A spec is comma-separated `key=value` pairs; one `-l` per label, all drawn in
one pass:

| Key | Meaning | Default |
| --- | --- | --- |
| `text` | text to draw (**required**) | — |
| `from` | when it appears | `0s` |
| `to` / `length` | when it disappears / how long it stays (one is **required**) | — |
| `position` | `top` or `bottom` | `bottom` |
| `color` | text color: name or `#RRGGBB`, optional `@alpha` | `white` |
| `size` | font size in pixels | `32` |
| `background` | band color behind the text, or `none` | `black@0.5` |

Write a literal comma in `text` as `\,`. Default output:
`<name>_labeled.mp4`. If it fails because ffmpeg lacks `drawtext` or a font,
the error says what to install or which `--font` to pass.

## Example: "record 30 seconds and caption the first 5"

```
vidcapture start -d 30s -o ./rec --json
# → {"ok":true,"output":"./rec/vidcapture_2026-11-30_10-00-00.mp4",…}
vidcapture label ./rec/vidcapture_2026-11-30_10-00-00.mp4 \
    -l "text=Intro,to=5s,position=top" --json
# → {"ok":true,"output":"./rec/vidcapture_2026-11-30_10-00-00_labeled.mp4",…}
```

Tell the user the final `output` path and any `warnings`.
