---
name: vidcapture-trailer
description: Use whenever someone asks to make a trailer, teaser, promo, launch video, product demo edit, or "a video like the ones on X" from screen recordings, clips, or images with vidcapture — music at chosen times, sound effects, animated text, bars, zoom in/out, transitions. Writes a timeline JSON and renders it with `vidcapture render`.
---

# Make a trailer with vidcapture

`vidcapture render` turns one JSON timeline into a finished MP4 in a single
ffmpeg pass. Your job is to turn the request into that timeline, check it,
look at a preview, and render.

## Loop

1. **Gather the footage.** List the source files and get their lengths and
   sizes (`ffprobe -v error -show_entries format=duration:stream=width,height -of csv=p=0 FILE`).
   For a screen recording, run `vidcapture zoom FILE --from A --to B` on each
   range you plan to use: it prints zoom keyframes that follow the cursor and
   typing, ready to paste into that clip's `zoom` (or write `"zoom": "auto"`).
   Watch the footage's key moments as frames when you cannot tell what is
   on screen: `ffmpeg -ss 12 -i FILE -frames:v 1 -update 1 frame.png`.
2. **Plan the beats before writing JSON.** Write a short beat sheet: second by
   second, what is on screen, what text appears, which sound hits. Trailers
   live on rhythm: cut and hit on the same instant.
3. **Write the timeline** next to the footage (paths are relative to it).
   `vidcapture render --schema` lists every field with its meaning; read it the
   first time.
4. **Check**: `vidcapture render trailer.json --check`. It prints JSON; on
   `"ok": false`, every entry in `errors` has the field `path`, a `message`,
   and a `hint`. Fix them all and check again. On success it reports the total
   `duration` — use it to verify the beat sheet.
5. **Preview**: `vidcapture render trailer.json --preview` writes
   `trailer_preview.mp4` and `trailer_preview.png`, a contact sheet of 8 frames.
   Look at the sheet: text readable and not overlapping, zooms framing the
   right thing, nothing cut off. Fix and preview again as needed.
6. **Render**: `vidcapture render trailer.json`. Report the output path and
   length. Re-renders never overwrite: a second render is `trailer_1.mp4`.

## How times work

- `clips` play in order. A clip's `from`/`to` pick the part of its *source*.
- `text`, `bars`, `effects`, and `audio[].at` are on the *rendered video's*
  clock, from 0.
- A `transition` on a clip overlaps it with the previous clip by its length,
  so the video is shorter than the sum of clips. `--check` gives the total.
- Zoom keyframes are measured from the start of *their clip*, in order, and
  each move must finish (`at` + `over`, default 0.5s) before the next starts.
- To place text on a moment in a clip: clip's start on the timeline + (moment
  in source − clip's `from`).

## Style recipes

**AI-model launch trailer (the X style)**, 15–30s, 1920x1080 or 1080x1920:
1. 0–2s black `color` card. `kicker` with `typewriter` ("INTRODUCING"),
   then a `hero` with `pop` on the name; `riser` under it, `hit` (or `boom`)
   on the exact frame the hero appears.
2. A `glitch` effect (0.2s) plus a `whoosh` into the first demo clip, joined
   with `fadeblack` or `zoomin`.
3. 3–4 demo clips of 2–4s each, each with one zoom toward the action
   (scale 1.6–2.2) or `"zoom": "auto"`, each introduced by a `lower-third`
   (`slide-left`) naming the capability. `whoosh` on every cut.
4. Cinema letterbox through the demo part: two black `bars`, top and bottom,
   height ≈ 8% of the frame.
5. End card: `color` clip, `title` with `glitch` or `focus`, `subtitle` with
   `slide-up` for the tagline/URL, `boom` + a `flash` effect (0.3s) on the reveal.
6. Music on the whole timeline with `fade_in` 1s, `fade_out` 1.5s and
   `duck: true`, so the effects and any voice cut through.

**Product demo walkthrough**, 30–90s: no letterbox; `caption` text explaining
each step; `"zoom": "auto"` on screen recordings; `fade` transitions; `click`
on key clicks; quieter music (`volume` 0.4, `duck: true`).

**Vertical teaser** (`"size": "1080x1920"`), 10–15s: `fit: "cover"` on
landscape footage, or keep `contain` with a brand `background`; big `hero`
text with `position: "top"` or `"bottom"`; fast cuts (1.5–2.5s).

## Taste rules

- One idea per text, 2–5 words. Never two text items in the same spot at once.
- Give every text at least 1.2s plus 0.3s per word on screen.
- Hit sounds land exactly on a cut or a text's `from`; a riser ends there.
- Zoom in before the action happens (start the move ~0.4s early) and hold.
- Brand color: pass it as `accent` (lower-third box) and in `bars`.
- Clips' own audio is usually noise in a trailer: `volume: 0` unless it is a
  voice or a meaningful sound.
- Music is the user's file; never invent one. Without music, build the
  soundtrack from `riser`, `hit`, `boom`, `whoosh`, `click`.

## When something fails

- `This ffmpeg was built without the ass filter`: text needs libass. The
  error prints the install command for the platform (on macOS,
  `brew install ffmpeg-full` and put it first on PATH).
- Any other ffmpeg failure prints its last lines; rerun with `-v` for the full
  log. A font that is not installed falls back silently: set `"font"` to one
  that is.
