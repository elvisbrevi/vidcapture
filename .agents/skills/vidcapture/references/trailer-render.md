# Trailer and timeline rendering: ffmpeg notes

Read this before working on timeline rendering (a `render` command, music and
sound-effect layers, ducking, styled or animated text, bars, zoom keyframes,
transitions). Each note below was checked by rendering with ffmpeg 6.1 and
reading frames or levels back, not by reading the filter docs.

## Planned shape (from the trailer research, 2026-11-30)

- The agent writes one declarative timeline JSON; vidcapture compiles it to a
  single ffmpeg command. Layers (clips, text, bars, audio) are independent
  tracks with their own window; every time value is a timespec, resolved with
  `parse_timespec` / `resolve_start_and_length` like cut ranges and label windows.
- Validation is a dry run (`--check`) that reports errors as JSON with a code,
  the failing field, and a suggested fix, so an agent can repair its own spec.
  Validation belongs in `cli.rs`-style parsing, compilation to a filtergraph in
  `ffmpeg.rs`, orchestration in its own module, matching the ownership map.
- Prefer named presets (`hero`, `lower-third`, `scale-in`, `typewriter`) over
  exposing ASS tags or ffmpeg expressions to the agent: fewer fields means
  fewer invalid specs.
- Changing how text is drawn (ASS instead of `drawtext`) revisits ADR 0003:
  write a new ADR rather than editing the old one.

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
- Easing lives in the expression: smootherstep of `p=clip((t-a)/(b-a),0,1)` is
  `p*p*p*(p*(6*p-15)+10)`.
- Verify a zoom by rendering the same frame through a static
  `scale=...,crop=...` reference and comparing; a command-argument test cannot
  show the anchoring bug above.

## Audio layers

- Place a sound at a time with `adelay=<ms>|<ms>` (one value per channel), then
  `apad` if it must last as long as the mix.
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

## Bars and transitions

- Timed colour bars: `drawbox=...:t=fill:enable='between(t,a,b)'`.
- `xfade` joins two clips; its `offset` is in the output timeline, so compute
  it from the accumulated clip lengths minus the overlaps.
