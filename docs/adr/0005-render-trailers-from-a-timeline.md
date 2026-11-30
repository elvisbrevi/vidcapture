# Render trailers from a JSON timeline compiled to one ffmpeg pass

`vidcapture render` reads a timeline JSON file (clips, text, bars, audio layers, effects) and compiles it into a single ffmpeg command: one `-filter_complex` graph for picture and sound, plus one ASS subtitle file for the text. `--check` validates without rendering and reports every problem as JSON with a code, the field's JSON path, and a hint. `vidcapture zoom` and `"zoom": "auto"` work out zoom keyframes from where the footage changes.

**Why a declarative timeline**: the main author of a trailer is an agent turning "make a launch trailer" into edits. A document it writes whole, validates, and fixes from structured errors is far more reliable than a sequence of commands whose intermediate files it must track. One document also keeps every time on one clock (the rendered video), and validation can check the whole of it at once: a text past the end, overlapping zoom moves, a transition on the first clip.

**Why ffmpeg only**: it keeps the promise in ADR 0001 — one binary that needs ffmpeg and nothing else. Every effect asked for (music at any time, fades, layered sound effects, ducking, bars, styled and animated text, eased zoom, transitions, glitch and flash) maps onto filters every full ffmpeg build has. The sound effects are synthesised (`aevalsrc`, `anoisesrc`), so no audio files ship with the tool and there is no licensing to track.

**Why ASS for timeline text, while `label` keeps `drawtext`**: `drawtext` evaluates position, size, and color only as it starts, so it cannot scale a word in, type it out, or slide it. libass animates all of that inside the text itself (`\t`, `\move`, `\fad`, per-event reveals), handles boxes, outlines, shadows, and letter spacing as style fields, and needs no filtergraph escaping for the text — only `{`, `}`, and `\` before `N`/`n`/`h` are special. ADR 0003 still holds for `label`, whose labels are static by design. The cost is a second filter dependency: an ffmpeg without libass renders everything but text, and the error says how to get one.

**Why auto-zoom reads the footage rather than logging the cursor**: logging the cursor needs a different API and a permission on each platform, and works only for recordings vidcapture made. The pixels that change between frames (the cursor, typing, a menu) are visible in any video. ffmpeg renders frame differences as 160x90 grayscale; vidcapture groups the changed areas into regions and zooms toward each one, the way Screen Studio-style tools group clicks.

**Alternatives considered**:

- **Remotion, Revideo, Motion Canvas** — unlimited animation, but each needs Node and a headless Chromium, and Remotion needs a paid licence for larger companies. Rejected for the core; a timeline could later be exported to one.
- **editly** — the closest existing JSON timeline (MIT). Rejected as a dependency: Node, headless-gl on Linux, a single maintainer, and no sidechain ducking or cursor zoom. Its layer vocabulary informed the timeline's.
- **More `vidcapture` subcommands chained by the agent** — each step re-encodes, intermediate files multiply, and nothing can validate the whole edit.
