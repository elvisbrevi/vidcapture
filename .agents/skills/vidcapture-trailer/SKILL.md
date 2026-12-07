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
   Its centers are for an unframed clip; under a `frame`, use `"zoom": "auto"`,
   which maps them into the window. When `vidcapture zoom` prints `[]` (a
   page switch or scroll, nothing small to follow), write
   `"zoom": {"auto": true, "fallback": "center-of-change"}` so the shot still
   moves: a slow push from 1 to 1.15 over the clip.
   If the user records for you, record with `vidcapture start --log-input`:
   with `<name>.input.json` beside the video, `render` draws a large smooth
   cursor with click ripples and `"zoom": "auto"` follows the clicks and
   typing. Add `"cursor": "hide-idle"` on long shots where the pointer rests,
   and `input_offset` (e.g. -0.2) if ripples land late.
   Watch the footage's key moments as frames when you cannot tell what is
   on screen: `ffmpeg -ss 12 -i FILE -frames:v 1 -update 1 frame.png`.
2. **Plan the beats before writing JSON.** Write a short beat sheet: second by
   second, what is on screen, what text appears, which sound hits. Use this
   arc: **hook** (0–3s: the result or the "wow", so a viewer knows what the
   product does before they scroll on) → **problem** (optional, one beat) →
   **demo** (one result per clip) → **CTA** (name + one action). Trailers live
   on rhythm: cut and hit on the same instant.
3. **Write the timeline** next to the footage (paths are relative to it).
   `vidcapture render --schema` lists every field with its meaning; read it the
   first time.
4. **Check**: `vidcapture render trailer.json --check`. It prints JSON; on
   `"ok": false`, every entry in `errors` has the field `path`, a `message`,
   and a `hint`. Fix them all and check again. On success it reports the total
   `duration` — use it to verify the beat sheet — and `warnings` in the same
   shape: texts too short to read, texts in the same spot at once, an empty
   or flat first frame, text under a vertical feed's buttons, text outside
   the central 90% (`outside_safe_zone`) or running into a bar
   (`text_on_bar`), and `low_contrast` text (it draws the timeline once,
   without text, and compares each unboxed text's color with the picture
   behind it). Fix them unless the user asked for that on purpose: a
   `shadow` or `stroke` fixes contrast. With `snap_to_beats`, `snapped` lists
   every time it moved.
5. **Preview**: `vidcapture render trailer.json --preview` writes
   `trailer_preview.mp4` and `trailer_preview.png`, a contact sheet of 8 frames.
   Look at the sheet: text readable and not overlapping, zooms framing the
   right thing, nothing cut off. Fix and preview again as needed.
6. **Render**: `vidcapture render trailer.json`. Report the output path and
   length. Re-renders never overwrite: a second render is `trailer_1.mp4`.
   Add what the user will publish in the same run: `--web` (≤720p copy for
   a landing page), `--gif` (README), `--webm`, `--poster 2.2s` (the
   `<video poster>` frame; pick a moment with the title on screen), and
   `--variants 1920x1080,1080x1920,1080x1080` for one file per feed. With
   variants, `--check` reports each size, so fix every size's warnings.

## How times work

- `clips` play in order. A clip's `from`/`to` pick the part of its *source*.
- `text`, `bars`, `effects`, and `audio[].at` are on the *rendered video's*
  clock, from 0.
- A `transition` on a clip overlaps it with the previous clip by its length,
  so the video is shorter than the sum of clips. `--check` gives the total.
- Zoom keyframes are measured from the start of *their clip*, in order, and
  each move must finish (`at` + `over`, default 0.5s) before the next starts.
- Tie times to clips instead of adding them up: give each clip an `id` and
  write `"from": "chat.start+0.3"`, `"to": "chat.end"`, `"at": "style.start-0.2"`
  (a `whoosh` just before the cut), or `"end-1s"`. A clip's `start`/`end` sit
  in the middle of its transitions, where the cut is seen, so a text ending on
  `chat.end` and one starting on `style.start` meet without overlapping.
  `--check` prints every clip's `start`, `end`, `visible_from`, `visible_to`.
- A moment in a clip's source plays at that clip's `visible_from` (from
  `--check`) + (moment − clip's `from`) / `speed`. With a ramp, add up each
  step: `[{"at": 1, "rate": 4}, {"at": 5, "rate": 1}]` plays source 0–1s in
  1s, 1–5s in 1s, then at normal speed.
- `"sfx": "auto"` on a text or effect places its sound on the same `from`,
  so moving the text moves the sound.

## Style recipes

**AI-model launch trailer (the X style)**, 15–30s, 1920x1080 or 1080x1920:
1. 0–2.5s hook: the most impressive result on screen from frame one (the
   finished output, the before/after), with a `hero` or `title` naming what
   it is, starting at 0s. The first frame is the thumbnail in X's feed:
   never open on an empty card. `hit` on the first cut.
2. A short name beat: a `split` text ("INTRODUCING\nName", `mask-reveal`),
   or a `kicker` with `typewriter` then a `hero` with `pop` on the name; `riser` under it, `hit` (or `boom`) on the
   exact frame the hero appears. A `glitch` (0.2s) plus a `whoosh` into the
   first demo clip, joined with `fadeblack` or `zoomin`.
3. 3–4 demo clips of 2–3s each, each showing one result, not the work
   before it: `speed` 3–4 over typing, loading, and waiting. One zoom toward
   the action (scale 1.6–2.2) or `"zoom": "auto"`. Name each capability in
   2–4 words, and vary it: alternate `lower-third` (`slide-left`) with a
   centered `title` (`pop` or `focus`) so the beats do not all look the same.
   `whoosh` on cuts, not on every one.
4. Cinema letterbox through the demo part: two black `bars`, top and bottom,
   height ≈ 8% of the frame, `"animate": "close"` so they slide in from the
   edges; a gradient color (`["#000000", "#000000@0"]`) softens the inner
   edge. A `zoom-punch` on the hit and `motion-blur` (0.3s) over a fast zoom
   sell the energy; keep `grain` at `strength` 0.3 so it does not bloat
   the file.
5. End card: `color` clip of at least 2.5s, `title` with `glitch` or
   `focus`, `subtitle` with `slide-up` for the one action (URL or install
   command), `boom` + a `flash` effect (0.3s) on the reveal.
6. Music on the whole timeline with `fade_in` 1s, `fade_out` 1.5s and
   `duck: true`, so the effects and any voice cut through.

**Product launch with a frame** (the Screen Studio / Linear look), 20–40s:
- `"frame": { "titlebar": "macos", "border": "#ffffff@0.12" }` on the
  timeline (`"plain"` for a kiosk or `--app` recording; leave it out for a
  recording that already shows a window) and a dark `background` gradient in
  the brand's colors: `{ "gradient": ["#0f0f14", "#2a1b3d"], "angle": 135 }`,
  or `{ "aurora": [...] }` for a background that moves.
- Open on the framed product at scale 1, then zoom to about 1.15–1.25 over
  0.8s: the window fills the frame, "the camera walks up to the app". Zoom
  further (1.6–2) toward the action, then back to 1 before the next cut.
- Title and end cards are `color` clips (never framed), in a color taken from
  the gradient, so cuts between them and the framed demo do not flash.
- No letterbox `bars`: the padding already frames the shot.
- Text sits in the padding: `kicker`/`title` with `position: "top"`, or a
  `lower-third` over the window's bottom edge.

**Product demo walkthrough**, 30–90s: no letterbox; `caption` text explaining
each step; `"zoom": "auto"` on screen recordings; `fade` transitions; `click`
on key clicks; quieter music (`volume` 0.4, `duck: true`).

**Changelog vertical** (`"size": "1080x1920"`), 15–25s, one beat per
change: a `color` card (or the framed clip of the change) of 2.5–3.5s, a
pill `badge` with the version at the top (`"radius": 1000`), a `title` of
2–4 words with `chars-up` and the key word under a `marker`, and the clip
itself with `fit: "contain"` over a gradient `background` (vertical frames
leave room above and below for text). Close with a `ticker` caption listing
the smaller fixes and an end card with the install command. `pop` or `click`
sfx on each badge, one `whoosh` per change. To post the same changelog on
landscape feeds too, keep `"size": "1080x1920"` and render
`--variants 1080x1920,1080x1080`; texts sit in fractions of the frame, so
check each size's warnings and contact sheet.

**Feature spotlight**, 6–12s, one feature: the clip at scale 1 for a beat,
then a `spotlight` on the control that matters (`"rect": [x, y, w, h]` in
fractions of the frame, `fade_in`/`fade_out` 0.3s, `strength` 0.8) while a
`lower-third` names it in 2–4 words; a `click` sfx where the user clicks and
a `zoom-punch` (0.35s) with a `hit` on the result. Close on a `title` with
`light-leak` (`strength` 0.5) over the reveal. With a frame, measure `rect`
on the final picture (`--preview` and the contact sheet), not the source.

**Vertical teaser** (`"size": "1080x1920"`), 10–15s: `fit: "cover"` on
landscape footage, or keep `contain` with a brand `background`; big `hero`
text with `position: "top"` or `"bottom"`; fast cuts (1.5–2.5s).

## Typography

- Ship the brand's font with the timeline: `"fonts": ["assets/Inter-Black.ttf"]`
  and `"font": "Inter"`; an installed font that is missing falls back silently.
- One name beat in one item: `"preset": "split"`, `"text": "MEET\nKuroko"`,
  instead of a kicker and a hero timed by hand. A number beat:
  `"preset": "stat"`, `"text": "4 h\nsaved every week"`, `"animate": "counter"`.
  A "NEW" tag: `"preset": "badge"` above a centered `title`.
- Mark the key words: `"text": "Answers in Teams **as you**"` with
  `"highlight": "#e8432e"`.
- Vary entrances and exits: `words` for a sentence, `mask-reveal` for a name,
  `exit: "slide-down"` or `"blur"` so not everything fades out.
- With the font file in `fonts` (they measure the text): `"radius": 1000` on
  a `badge` makes a pill, `"radius": 12` rounds a `lower-third` or
  `caption`; `"marker": "#7c3aed"` sweeps a highlighter under the
  `**words**`; `chars-up` raises the letters one by one; `ticker` runs a
  `caption` across the bottom for the whole text (a news crawl) and fades
  at the end. Without the
  file `--check` says `needs_font_file`.
- Over busy footage give white text a `shadow` (`{ "blur": 12, "offset":
  [0, 8] }`) or a `stroke` rather than a box.

## Taste rules

- One idea per text, 2–5 words. Never two text items in the same spot at once.
- Give every text at least 1.2s plus 0.3s per word on screen.
- Hit sounds land exactly on a cut or a text's `from`; a riser ends there.
- Zoom in before the action happens (start the move ~0.4s early) and hold.
- Show results, not typing: a command or form that takes 6s to fill plays at
  `speed` 3, and the result it produces stays at 1. In one clip, ramp it:
  `"speed": [{"at": 0, "rate": 4}, {"at": 6, "rate": 1}]` (source seconds
  from `from`) skims the typing and lands on the result at normal speed. Zoom times are on the
  sped-up clock, so give a sped-up clip `"zoom": "auto"` rather than pasting
  `vidcapture zoom` output.
- Vary the rhythm: cut on every 2nd or 4th beat or on musical phrases, not on
  every beat, and do not stack zoom + glitch + fast text on the same moment.
- It must work muted: most feeds autoplay without sound, so the text alone
  tells the story. Read the contact sheet as if there were no audio.
- Vertical (1080x1920): keep text in the center band; the bottom fifth sits
  under the app's buttons and captions.
- Brand color: pass it as `accent` (lower-third box) and in `bars`.
- Clips' own audio is usually noise in a trailer: `volume: 0` unless it is a
  voice or a meaningful sound.
- Music is the user's file; never invent one. Without music, build the
  soundtrack from the built-in sounds: `{"sfx": "beat", "bpm": 110,
  "volume": 0.5}` as a minimal bed, `riser`/`rise-short` before a reveal,
  `hit`/`boom` on it, `whoosh`/`swoosh-reverse` on cuts, `pop` on badges.
- `"sfx": "auto"` on texts and effects gives each its matching sound (pop,
  typing, glitch, whoosh; hit on `zoom-punch`, boom on `shake`). Use it on
  a few key moments, not on every text.

## Music and the beat

- Measure the song: `vidcapture beats music.mp3` prints `{"bpm", "first_beat"}`.
  Put both on its audio layer (`"bpm": 128, "first_beat": 0.42`) and set
  `"snap_to_beats": true` on the timeline: cuts and the starts of texts,
  effects and sound effects within a quarter beat move onto the beat (a
  video clip only gets shorter). Plan cuts on every 2nd or 4th beat
  (60 / bpm seconds apart) and let the snap fix the last few milliseconds.
  If `bpm` sounds doubled or halved, halve or double it by hand.
- Without a song, the `beat` sound is the grid: `{"sfx": "beat", "bpm": 120}`.
- Where to get music (licences change: open the track's page and read its
  licence before using it, and keep the credit line the user must publish):
  - **Pixabay Music**: Pixabay Content License, commercial use with no
    credit needed; some tracks are registered with YouTube Content ID, so
    check the track page before publishing on YouTube.
  - **YouTube Audio Library**: cleared for videos on YouTube; for a landing
    page or X, check each track's licence column, and credit `CC BY` tracks.
  - **incompetech.com (Kevin MacLeod)**: CC BY 4.0 (some older tracks 3.0):
    credit "Title Kevin MacLeod (incompetech.com), Licensed under Creative
    Commons: By Attribution 4.0" where viewers can find it.
  - **Free Music Archive**: a licence per track; skip `NC` (non-commercial)
    for a product launch and `ND` (no derivatives), since cutting and
    mixing the track changes it.
  If you cannot open those sites from where you run (a sandbox's network
  allow list), say so and ask the user for the file and its licence; never
  guess a licence.

## When something fails

- `This ffmpeg was built without the ass filter`: text needs libass. The
  error prints the install command for the platform (on macOS,
  `brew install ffmpeg-full` and put it first on PATH).
- Any other ffmpeg failure prints its last lines; rerun with `-v` for the full
  log. A font that is not installed falls back silently: set `"font"` to one
  that is.
