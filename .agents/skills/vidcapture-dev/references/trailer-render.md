# Trailer and timeline rendering: ffmpeg notes

Read this before working on timeline rendering (a `render` command, music and
sound-effect layers, ducking, styled or animated text, bars, zoom keyframes,
transitions). Each note below was checked by rendering with ffmpeg 6.1 and
reading frames or levels back, not by reading the filter docs.

## Shape (ADR 0005)

- The agent writes one declarative timeline JSON; `compose.rs` compiles it to
  a single ffmpeg command. Clips play in order; text, bars, effects, and
  audio layers are placed on the rendered video's clock. Every time value is
  a timespec or a number of seconds.
- Validation collects every problem as an `Issue` (code, JSON path, hint);
  `--check` prints them as JSON. When a clip is broken the video's length is
  unknown, so the end-of-video checks are skipped rather than reported for
  every window.
- Agents get named presets (`hero`, `lower-third`, `pop`, `typewriter`)
  instead of ASS tags or ffmpeg expressions: fewer fields, fewer invalid specs.
- Timeline text is ASS (libass); `label` keeps `drawtext` (ADR 0003).

## Zoom and pan

- `crop`'s `w` and `h` are evaluated once at configuration. A zoom written as
  `crop=w='iw/z(t)':...` renders a static frame. Scale per frame instead, then
  crop to a fixed size:
  `scale=w='trunc(W*Z/2)*2':h='trunc(H*Z/2)*2':eval=frame,crop=W:H:X:Y`.
- After a per-frame `scale`, `crop` still sees the first frame's `iw`/`ih`.
  Compute the crop offset from the same zoom expression
  (`X='(W*Z-W)/2'`), not from `iw`, or the zoom anchors to the top-left corner.
- `zoompan=z='<expr of in_time>':x='iw/2-iw/zoom/2':y='ih/2-ih/zoom/2':d=1:s=WxH:fps=F`
  gives the same frames as the scale+crop route. Use `in_time`, not `t`, and
  `d=1` so each input frame yields one output frame.
- `cropdetect` cannot find small activity: it keeps a row or column only when
  its average passes the limit, so a cursor in a white frame is never found.
  Auto-zoom reads raw 160x90 difference frames and finds the box itself.
- Easing lives in the expression: smootherstep of `p=clip((t-a)/(b-a),0,1)` is
  `p*p*p*(p*(6*p-15)+10)`.
- Verify a zoom by rendering the same frame through a static
  `scale=...,crop=...` reference and comparing; a command-argument test cannot
  show the anchoring bug above.

## Frame and backdrop

- Anything static (the window's rounded-corner mask, border, title-bar dots,
  shadow, a gradient backdrop) is drawn once by `geq`/`gblur` on a one-frame
  source and repeated with `trim=end_frame=1,loop=loop=-1:size=1,trim=duration=L`.
  `geq` per frame at 1080p is many times slower.
- Corners: `alphamerge` a gray mask onto the window, then `overlay` it on the
  backdrop; the decor (border, dots) is overlaid before the mask so the mask
  clips it too.
- `gradients` rotates even at its minimum `speed` (1e-5), and its first frame
  ignores `x0..y1`; use it only for the aurora, and `geq` for a still gradient.
- One backdrop stream runs for the whole video, `split` per clip and cut with
  `trim=start=<visible_from>`, so an aurora does not jump at a cut.

## Audio layers

- Place a sound at a time by concatenating `anullsrc=...:d=<start>` before it.
  `adelay` right after a generated source (`aevalsrc`, `sine`) let the start
  of the sound through undelayed in ffmpeg 6.1, though it delayed a file
  input correctly. Check placement with `silencedetect=n=-50dB:d=0.05`.
- Mix layers with `amix=inputs=N:duration=first:normalize=0`. The default
  `normalize=1` divides every input's volume by the input count, so adding a
  sound effect makes the music quieter everywhere.
- Ducking is `sidechaincompress` with the music as the first input and the
  key (voice or effects, via `asplit` when the key is also mixed in) as the
  second. `threshold=0.05:ratio=8:attack=5:release=200` dropped a test tone by
  about 10 dB under a whoosh. Check ducking by measuring `volumedetect` on short
  windows before, during, and after the key.
- Bundled sound effects can be synthesised (`anoisesrc` + `highpass` + `afade`
  for a whoosh, `sine` with a fast `afade` for a hit), which avoids shipping
  third-party audio and its licences.

## Text

- The `ass` filter (libass) handles styled and animated text: styles carry
  font, size, colours, outline, shadow, alignment; inline tags animate
  (`\fad`, `\t(...)` for scale/colour/rotation over time, `\move`, `\k` for
  per-letter reveal). Generate the `.ass` file into a temp path and clean it up
  with the output's partial-file handling.
- ASS colours are `&HAABBGGRR` (alpha first, blue before red, alpha 00 is
  opaque): convert from `#RRGGBB` in one tested helper.
- Like `drawtext`, `ass` needs a build with libass. Diagnose its absence the way
  `diagnose_drawtext_failure` does, with platform advice from `platform.rs`.
- Gradients inside text, real motion blur, and 3D are out of ffmpeg's reach:
  render them to an image or alpha clip and `overlay` it.
- libass does not report text widths. `font.rs` reads advances from the
  `fonts` files (`cmap`, `hmtx`; scale `\fs / (OS/2 winAscent + winDescent)`,
  which is how libass sizes text) for rounded boxes, markers, chars-up and
  ticker, plus pair kerning from `GPOS` (`kern` feature, PairPos 1/2,
  extension lookups) or the old `kern` table. The ASS sets `Kerning: yes`
  (libass leaves it off by default), and libass skips kerning on text with
  letter spacing, so `Font::width` does too. Measured within 1% of rendered
  Inter and DejaVu.
  Shapes are `\p1` drawings from (0,0) placed by their top-left corner
  (`\an7`), on layer 0 under the text; the style's box is hidden with
  `\3a&HFF&\4a&HFF&`.
- libass has no line spacing: `line_height` draws each line as its own
  event at a computed `\pos`, each entering up to 150 ms after the last. A shadow with its own blur is a copy of the
  text on layer 0 (`\bord0\shad0\blur`), since `\blur` on one event also
  softens the letters. `\pos`/`\move` are used only when the text moves
  from its default anchor, so existing timelines keep their ASS.
- `ass=...:fontsdir=DIR` loads every font in DIR by family name; the
  renderer copies `fonts` there next to the ASS file.

## Speed

- A clip's `speed` reads `length * speed` of source (`-t`), then
  `setpts=(PTS-STARTPTS)/speed` before the fit and `atempo=speed` on its
  audio. One `atempo` takes 0.5 to 100, hence the 0.5–8 range.
- Auto-zoom analyses the source range, so its keyframe times are divided by
  the speed to land on the clip's clock.
- `Clip.speed` is a list of `(source seconds, rate)` steps; map times with
  `timeline::output_time`/`source_time`, never `* speed`. One step keeps the
  old `setpts`/`atempo` graph. A ramp is one `setpts='(if(lt((T-STARTT),a),…))/TB'`
  on the picture (piecewise, quoted for the commas), and on the sound an
  `asplit` into one `atrim` + `asetpts` + `atempo` per step, `concat`ed
  back: `atempo` cannot follow a changing rate, so steps are constant.

## Sounds, beats and snapping

- Every built-in sound is an `aevalsrc`/`anoisesrc` expression in
  `sfx_source`; `beat` reads its period from the layer's `beats` grid and has
  no natural length (plays to the end).
- `sfx` on a text or effect becomes an ordinary `AudioLayer` in `resolve`
  (appended after the timeline's own `audio`; `--check` paths are
  `text[i].sfx.at`). Typing lasts `typing_step × letters`, shared with the
  typewriter in `compose.rs`.
- `vidcapture beats` reads mono f32 PCM at 11025 Hz from ffmpeg, takes the
  rise in log energy per 128 samples, and scores every 0.1 bpm from 70 to
  180 and every phase by the mean onset on its grid, weighted toward 120 bpm
  so half and double tempo do not win ties.
- `snap_to_beats` runs after the timeline resolves, on absolute times:
  each cut moves by changing the clip before it, and everything from the
  earlier of the old cut and the beat moves with it (so relative times stay
  relative and nothing in between is squeezed to zero); beds and songs that
  reached the end are stretched to the new end. Then starts snap; a riser
  lands its end, and a `text[i].sfx` cue follows its owner's move only.

## Picture checks

- `--check`'s `low_contrast` and `flat_first_frame` come from one ffmpeg run
  of `render_graph` without the ASS, mapped to `-r 10 -s 192xH -pix_fmt gray`
  rawvideo on stdout (and `[aout]` to `-f null`, as an unmapped labeled
  output is an error), cut at the last sampled time. Gray is video range:
  (Y − 16) / 219. Contrast is the WCAG ratio, skipped for texts with a box,
  stroke or shadow.
- `outside_safe_zone` and `text_on_bar` need no picture: `compose::text_box`
  places the text as `text_events` does (`text_shift`), measuring its width
  with a `fonts` file or guessing 0.55 sizes per letter. The safe zone
  checks the sides only when measured; contrast samples the guessed box too.

## Bars and transitions

- `drawbox` evaluates `x`, `y`, `w`, `h` once, like `crop`: a box cannot move.
  Bars are a `color` source overlaid with `overlay`, whose `x`/`y` are
  per-frame, gated by `enable='between(t,a,b)'`.
- `xfade` joins two clips; its `offset` is in the output timeline, so compute
  it from the accumulated clip lengths minus the overlaps.
- `xfade` refuses inputs on different timebases, and `concat` outputs on
  1/1000000 (AVTB) whatever its inputs use, so a transition after a cut
  failed. Every clip ends in `settb=AVTB`, so all joins agree.

## Effects with strength and fades

- An effect at strength 1 without fades stays a filter in the main chain with
  `enable=`, so old timelines keep their graph. Otherwise the stream is
  `split`, the effect runs on one copy, and `blend` mixes it back:
  `all_opacity` for a constant strength (fast), `all_expr` with `T` for
  fades (per-pixel, so only inside the window via `enable`).
- Grain, glitch, blur, flash and chromatic scale their own amount by
  strength (grain's noise amplitude drives bitrate); vignette, mono,
  motion-blur, color-grade, light-leak and spotlight are mixed by it.
- Shake scales a copy by 1.02 and moves the crop inside it, overlaid only in
  its window, so the rest of the video keeps its full frame. Zoom-punch reuses
  `zoom_filter` with two keys on absolute time.
- Spotlight and light-leak sources are `still()` images (geq once), shifted
  with `setpts=PTS+start/TB` so the overlay meets them at the effect's start,
  and `eof_action=pass` after it.
- Bars: `close` moves the bar from beyond its edge (overlay `y`), a gradient
  bar is a `geq` still with alpha, the accent a `drawbox` on the bar source.

## Extra outputs and variants

- `--web`, `--gif`, `--webm` and `--poster` are each one more ffmpeg pass over
  the rendered mp4 (`build_extra_command` in `render.rs`), named with
  `with_extension` (`trailer.web.mp4`, `trailer.poster.png`) and
  `avoid_collision`. They never re-run the filter graph.
- The GIF builds its palette in the same pass: `split[a][b];[a]palettegen[p];[b][p]paletteuse`.
- The web copy caps the *shorter* side at 720 so vertical videos shrink too:
  `scale='if(gt(iw,ih),-2,min(720,iw))':'if(gt(iw,ih),min(720,ih),-2)'`.
- `--size`/`--variants` replace `spec.size` before `resolve`, so every
  fraction-based layout and the frame's window recompute per size. A
  variant's size goes into the file name, including a file given with `-o`.
- Missing `libvpx-vp9`/`libopus` shows up as `Unknown encoder '…'` and is
  mapped to an install hint in `run_ffmpeg`.

## Input log and cursor

- `start --log-input` polls (≈60 Hz) instead of hooking: libX11 opened with
  `dlopen` (`XQueryPointer`, `XQueryKeymap`) on X11, CoreGraphics on macOS
  (`CGEventSourceButtonState`, `CGEventSourceSecondsSinceLastEventType` for key
  presses: times only, never which key). No build deps, no Input Monitoring.
- x11grab gets `-draw_mouse 0`; avfoundation already leaves the pointer out.
- The cursor ASS is applied to the clip's *source* frames (`source_filters`),
  before speed, scale, frame and zoom, so it follows them all; its times are
  log time + `input_offset` − the clip's `from`.
- libass places a `\p1` drawing by its size from (0, 0): draw the ripple
  circle in 0..2r, or `\an5` will not center it.
