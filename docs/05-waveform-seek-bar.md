# 05: Waveform seek bar

A plan to replace the player bar's seek slider with a waveform that is also the seek bar, like the
one in MusicBee, and to give each row of the channel table a small waveform of its channel. Written
on 2026-12-04, at `f14542a` (v0.3.0). **Built** on 2026-12-04 as Phase 9 of `01-plan.md`, which
records what was checked and the choices made while building it.

## 1. Summary

**Verdict: feasible, size M to L (about 2.5 to 3.5 days).** Slint 1.18 has everything needed, the
core already reads a session from any frame (`SessionAudio` in `playback.rs`), and the level scan of
Phase 8 already reads a session the way the waveforms need.

The waveforms are an **approximation sized to the screen**: a few short pieces of audio are read for
each column of the waveform, never the whole session. The bar is at most about 2000 physical pixels
wide, so it can't show more detail than 2000 columns, and a column of a 5-minute session covers
about 150 ms. Samples of that are enough to show the session's shape: songs, gaps, talking, loud and
quiet parts. The amount read is fixed, whatever the session's length (§3).

What the user gets:
- **A waveform seek bar** in place of the seek slider: the whole session, all channels, the played
  part in the accent colour, the markers as lines. Click or drag to seek; hovering shows the time
  under the pointer; the arrow keys, Home and End work as they do on the slider now.
- **A waveform in each channel row**, between the name and the level meter: that channel alone,
  with the playhead, and a click seeks there. Seeing which channel holds the kick, the talk or
  nothing makes naming channels quicker.
- One scan feeds the seek bar, the row waveforms and the level meters, and reads no more than the
  level scan does now.

## 2. Decisions

From the interview on 2026-12-04.

| # | Decision |
|---|---|
| W1 | The seek bar always shows **all channels** of the session together. It doesn't change with **Listen**, the solo or the ticks. |
| W2 | **Two tones**: a solid body for the average loudness (RMS) and a lighter edge for the peaks, mirrored around the middle, as in MusicBee. Both the seek bar and the rows. |
| W3 | **Scale:** each waveform is normalised to its own loudest peak, raised by **at most 30 dB**, so a quiet channel fills its height but a silent one stays a flat line. Rows are scaled each on their own, like the seek bar; the level meter beside each row gives the real level. |
| W4 | **Row waveforms are part of this feature.** Each row shows its own channel, also each side of a stereo pair, so a dead or swapped side shows. |
| W5 | Row waveforms show the **played part and the playhead**, and a **click seeks** there. Clicking doesn't change the solo. |
| W6 | The row waveform **fills the free width between the name and the level meter**. The meter stays, with its dB value and "silent". |
| W7 | When no session is loaded, the rows show the **first ticked session**, as the level meters do: no playhead, and clicking does nothing. |
| W8 | When the table is too narrow (less than about **80 px** for the waveform), the rows **hide** their waveforms and look as they do today. The seek bar always shows. |
| W9 | **Markers** on the seek bar only, as thin lines; a click near one jumps exactly to it. |
| W10 | **Accuracy:** **4 pieces of 128 frames** spread across each column from the start, not one piece of 512. Same amount of data, better chance of catching short hits. Playback doesn't refine it. |
| W11 | **Seeking:** pressing and dragging moves the playhead and the time; the audio jumps on release. A plain click seeks at once. As the slider does now. No scrubbing. |
| W12 | The seek bar is **about 64 px** tall. |
| W13 | Seek bar extras: a **hover line and time label**. **Keys** as on today's slider: Left and Right ±5 s, Home and End. No Page Up/Down, no mouse wheel. |

## 3. Findings

### 3.1 What exists

| Part | Where | Relevant to the waveforms |
|---|---|---|
| Seek slider | `ui/player.slint:159` | A Fluent `Slider`, `accessible-label: "Position"`, step 5 s; `dragging` stops playback from moving it; `released` calls `seek`. Keyboard: arrows, Home, End. |
| Position updates | `ui/player.rs` `refresh`, every 50 ms | Sets `PlayerState.position` in seconds unless `dragging`. |
| Reading audio | `playback.rs` `SessionAudio::read` | Reads any frames across takes. Private; the waveform scan needs it. |
| Level scan | `playback.rs` `scan_levels`, `ui/levels.rs` | Reads up to 256 evenly spaced pieces of 4096 frames on a thread, cancellable. Keeps one peak per channel, per session, in a `HashMap`. Shows the loaded session, or else the first ticked one. |
| Levels from playback | `Renderer::peaks`, `levels::raise` | The player raises the peaks to what it read. Stays as it is. |
| Channel rows | `ui/split.slint:364` | A `ListView` of 38 px rows: Extract, Solo, Name (stretches), level meter, Stereo. The model is `SplitState.channels` of `ChannelRow`. |
| Player layout | `ui/player.slint` | One line until a session is loaded (§4.5 of `03`), then two rows. The seek slider sits between the two times in the second row. |
| Window | `ui/app.slint` | Minimum 800 × 560; femtovg renderer with the software renderer as fallback. |

### 3.2 Slint 1.18 can do it

Checked in the 1.18.1 sources in the cargo registry:

- **Drawing.** Two ways work on both renderers: a `Path` whose `commands` string is built in Rust
  (the software renderer has path support through `zeno`), or an `Image` from a
  `SharedPixelBuffer` drawn in Rust, shown with `colorize`, which both renderers support
  (`i-slint-renderer-software/draw_functions.rs`).

  **Chosen: the image.** Rust draws an alpha mask at the element's size in physical pixels (`1phx`),
  and Slint colours it with `colorize: Palette...`, so the theme (light or dark) needs no new
  drawing. The played part is the same image a second time, in the accent colour, inside a clipping
  `Rectangle` as wide as the position. So the 50 ms position updates only move a clip edge; a mask
  is drawn again only when the size or the data change. A path would be redrawn in full on every
  update, 33 times over with the rows.
- **Size changes.** `changed width => { ... }` (property change callbacks, in 1.18's parser) tells
  Rust the new size, which draws the masks again.
- **Input.** `TouchArea` gives `pressed`, `moved`, `released`, `mouse-x` and `has-hover`, enough for
  click, drag and hover. A `FocusScope` gives the keys.
- **Accessibility.** The Fluent slider itself is built from `accessible-role: slider`,
  `accessible-value`, `-minimum`, `-maximum`, `-step` and the `accessible-action-set-value`,
  `-increment` and `-decrement` callbacks (`widgets/fluent/slider.slint`). A custom element can
  declare the same, so screen readers and the UI Automation test scripts still find a "Position"
  slider with a RangeValue pattern.

### 3.3 Reading cost

Reading every sample is out of the question on a card: X-Live audio is 192 KB/s per channel at
48 kHz, so a 1-hour 16-channel session is 11 GB, 2 to 9 minutes from an SD card. Nothing on screen
needs that.

Instead, each waveform has **2048 columns**, and the scan reads **4 pieces of 128 frames (about
2.7 ms each), spread evenly across each column** (W10). That is 1 M frames whatever the session's
length, the same amount the level scan reads now:

| Channels | Read | Reads | SSD | SD card (20 to 90 MB/s) |
|---|---|---|---|---|
| 8 | 32 MB | 8192 of 4 KB | instant | about 2 s |
| 16 | 64 MB | 8192 of 8 KB | instant | 1 to 4 s |
| 32 | 128 MB | 8192 of 16 KB | well under 1 s | 2 to 7 s |

The card times are estimates: 8192 small reads cost more than the same data in a few large reads,
and SD cards differ a lot in small random reads. Measure on a card (§6). A session shorter than
2048 × 512 frames (about 22 s) is read whole, so its waveforms are exact.

To make even a slow card feel quick, the columns are read **coarse to fine**: every 64th column
first, then every 32nd, and so on. After 1/64 of the reading, the whole session's shape is on
screen; it then sharpens. Columns not read yet are drawn from the nearest column that was.

**What the approximation gets wrong.** Four short pieces of a 150 ms column miss whatever happens
between them. Sustained sound (music, speech, room noise) shows true to within a few dB. A single
short hit in a quiet stretch may be missed or drawn too low, and the peaks are generally a little
lower than the truth. For finding your way around a recording that doesn't matter, and the split
still measures every sample for "skip silent".

### 3.4 What MusicBee does, and what to take

MusicBee's waveform bar shows the whole track as mirrored bars, the played part in another colour,
seeks on click, and shows the time on hover. Take all of that. MusicBee reads the file once and
caches it; with a scan of a few seconds at most, no cache is needed. There is no zoom: this is an
overview for moving around a recording, not an editor, and zooming is exactly what would need more
of the file.

## 4. Design

### 4.1 Data: `xlive-core/src/overview.rs`

A new module, so `playback.rs` stays about playing. No Slint in it, so all of it is unit-tested.

```rust
/// The loudness of each channel over the course of a session, in columns.
pub struct Overview {
    channels: usize,
    /// Session frames per column; the last column may be shorter.
    column_frames: u64,
    /// For each column, then each channel: peak and RMS of the pieces read, as the top 16 bits
    /// of the X-Live sample.
    peak: Vec<u16>,
    rms: Vec<u16>,
    /// For each column: read yet or not.
    read: Vec<bool>,
}
```

- **Columns:** 2048, or fewer for a short session, so a column is never shorter than 512 frames
  (the 4 pieces). 2048 is wider than the seek bar in physical pixels at most window sizes, so
  columns are usually merged when drawn; a maximised window on a large high-DPI screen stretches
  them a little. Memory: 2048 × 32 channels × 2 × 2 bytes = 256 KB for the largest session.
- **`scan_overview(session, overview, cancelled, progress)`:** reads 4 pieces of 128 frames spread
  across each column (W10), coarse to fine (§3.3), and reports finished columns through
  `progress`, so the UI can show them as they come. Short sessions are read whole.
- **`Overview::levels() -> Levels`:** the peak of each channel over all columns, `complete` when the
  session was read whole. This replaces `scan_levels`.
- **`render_mask(overview, channels, width, height) -> Vec<u8>`:** the alpha mask for a set of
  channels: all of them for the seek bar (W1), one for a row (W4). For each pixel column, the
  largest peak and RMS of those channels over the columns it covers (or the nearest read column);
  mirrored around the middle; RMS fully opaque and the peak beyond it at about 50 % (W2).
- **Scale (W3):** linear, normalised to the loudest peak of the channels drawn, over the session,
  raised by at most 30 dB. A vocal channel peaking at -30 dBFS fills its height; a channel at
  -90 dBFS stays a flat line instead of showing its noise at full height.
- `SessionAudio` becomes `pub(crate)` so both modules use it.

For the seek bar, a column takes the loudest channel, not the level of a mix. It shows where
anything is playing, which is the point, and a noisy unused channel can't raise it much, because
the scale follows the loudest channel in the session.

### 4.2 The seek bar: `WaveformSeek` in `ui/player.slint`

Replaces the `Slider` between the two times. About 64 px tall (W12), so the player bar grows by
about 36 px over today's; the buttons, the times and **Close** stay centred beside it.

```
Session title                         Listen [Ticked channels v]  Volume [---o-]
                                ▁▃▅█▇▅▃▂▁▂▅▇█▇▅▃▁▁▂▃▅▇▆▄▂▁
[Pause] [Stop] [-10 s] [+10 s]  0:15 ▃▅██▇▅▃▃▂▅▇██▇▅▃▂▂▃▅▇▇▆▄  3:50 [Close]
                                ▁▃▅█▇▅▃▂▁▂▅▇█▇▅▃▁▁▂▃▅▇▆▄▂▁
                                     ^ played part in the accent colour
```

- **Look:** the mask, `colorize: Palette.foreground` at about 45 % opacity; the played part the
  same image clipped to the position, `colorize: Palette.accent-background`; a 1 px playhead line;
  markers as 1 px lines in a third colour, full height (W9). A border and corner radius as the
  other controls. Focus shown with the same 2 px accent border as the solo button.
- **Pointer (W11):** pressing sets `dragging` and moves the position to the pointer; moving drags
  it; releasing calls `seek`, as the slider's `released` does now, so `player.rs` doesn't change
  here. A click near a marker (within 4 px) jumps to the marker exactly.
- **Hover (W13):** while hovering, a thin line and a small time label (`PlayerState.time(...)`)
  follow the pointer. The label stays inside the bar at its ends.
- **Keys (W13)**, when focused after a click or Tab: Left and Right ±5 s, Home and End, as the
  slider. Space, Up and Down are rejected, so they still reach the Split tab's `FocusScope`
  (play/pause and the solo).
- **Accessibility:** `accessible-role: slider`, `accessible-label: "Position"`, value, minimum,
  maximum, step 5, and the three accessible actions calling `seek`. The UI Automation scripts that
  used the slider keep working.
- **Size:** `changed width` and `changed height` call `PlayerState.waveform-resized(w / 1phx,
  h / 1phx)`; Rust draws the mask and sets `PlayerState.waveform` (an `image`). Resizing only
  redraws from the columns already read; it never reads the session again. New `PlayerState`
  properties: `waveform: image`, `markers: [float]` (seconds).

### 4.3 The row waveforms: `RowWave` in `ui/split.slint`

A new element in each channel row, between the name (or "(right of n)") and the level meter (W6).

- **Size:** the name and the waveform share the stretch; the name gets a minimum width (about
  120 px) and a preferred width, so it stays usable. Height: the row's 38 px minus padding, about
  28 px.
- **Hidden when narrow (W8):** shown only when the channel table is wide enough to leave about 80 px
  for it. In Slint, the simplest form is a condition on the table's width (worked out once the
  other columns' widths are known); the rows then look exactly as they do today.
- **Data:** a separate model, `SplitState.waves: [image]`, indexed by channel number, rather than a
  field in `ChannelRow`. The scan updates the waves up to 10 times a second; keeping them out of
  `ChannelRow` means those updates never touch the row data a name field is bound to while the
  user types in it.
- **Look:** as the seek bar, smaller: the mask in the foreground colour, and while a session is
  loaded, the played part in the accent colour and a 1 px playhead, from the same
  `PlayerState.position` and `length`. No markers (W9) and no hover label. A row of a channel past
  the session (not `recorded`) shows nothing.
- **Click (W5, W11):** seeks the player there, through `PlayerState.seek`; dragging previews as on
  the seek bar. It doesn't change the solo. With no session loaded (W7), clicking does nothing, and
  the tooltip says "Play a session to seek".
- **Not focusable:** 32 more Tab stops would make the table hard to use by keyboard. The seek bar
  is the keyboard and screen reader way to seek; the row waveforms have `accessible-role: image`
  and a label such as "Waveform of channel 5".
- **Which session (W7):** the one the level meters show: the loaded one, or else the first ticked
  one. The line under the table already names it.
- **Size changes:** every row's waveform has the same size, so the first row's `changed width`
  calls `SplitState.waves-resized(w, h)`, and Rust draws all 32 masks. 32 masks of about
  300 × 28 px take a millisecond or two.

### 4.4 Threads: `ui/overview.rs` in the app

Replaces the scan in `ui/levels.rs`, and owns a `HashMap<PathBuf, Overview>` in place of
`LevelsState::found`. It scans the session the levels show (the loaded one, or else the first
ticked one), as the level scan does now. A new target cancels the scan of the old one.

- The scan thread sends finished columns to the UI thread at most 10 times a second, through
  `on_ui_thread`. The UI thread merges them, refreshes the levels (`levels::show`), redraws the row
  waveforms, and, if the session is loaded, the seek bar.
- The levels keep their own `Levels`, raised by playback as now; the overview only replaces where
  the quick scan's numbers come from.
- Overviews are kept for the run of the app, like the levels now, so closing and reopening a
  session, or ticking it after playing it, doesn't read it again.
- On a card, the scan and the start of playback read the same device for a few seconds. The level
  scan already does this today; the reads are small, and the coarse-to-fine order means a whole
  waveform is on screen early.

## 5. Steps

Each step ends with `mise run ci` passing.

1. **Core data (M).** `overview.rs`: `Overview`, the scan, `levels()`, `render_mask`; make
   `SessionAudio` `pub(crate)`. Tests on `SessionFixture`:
   - a short session is read whole: every column holds the true peak of every channel, across 3
     takes and a column that spans a take boundary, and `levels()` matches `true_peaks` with
     `complete` set;
   - a long session reads at most the budget (1 M frames), 4 pieces per column, every column is
     read, and no value exceeds the true one;
   - the coarse-to-fine order: after the first round, every 64th column is read and the mask has
     no gaps;
   - cancelling stops the scan and keeps finished columns;
   - `render_mask`: width and height respected, mirrored, two tones, more pixel columns than
     columns, more columns than pixel columns, all channels against one, the 30 dB limit, a silent
     channel as a flat line.
2. **Levels from the overview (S).** Swap `levels.rs` onto `ui/overview.rs` and remove
   `scan_levels`. The meters and their texts behave as before.
3. **The seek bar (M).** `WaveformSeek` in `player.slint` with drawing, pointer, hover, keys,
   markers and accessibility; `waveform-resized` and the mask in `ui/player.rs`; markers from
   `session.log.markers`.
4. **The row waveforms (M).** `RowWave` in `split.slint`, the `waves` model, `waves-resized`, the
   click, the narrow-table rule; redraw when the levels' session changes.
5. **Look at real recordings.** Compare the waveforms of a few example sessions with the same files
   in a DAW. Measure the scan from an SD card or card reader.
6. **Docs (S).** README "Listening" and "Splitting" (the seek bar, the row waveforms, click, hover,
   keys, markers) and the screenshot; `01-plan.md` Phase 9 with what was checked.

## 6. Done when

- The core tests in step 1 pass.
- In the release build, driven through UI Automation on the example recordings (with
  `config.json` backed up and restored):
  - the waveforms' outline appears within a moment of **Play** (or of ticking a session, for the
    rows), then sharpens;
  - a click near the end of the seek bar seeks there, and a drag moves the position only on
    release; the same on a row waveform, and the solo doesn't change;
  - with no session loaded, the rows show the first ticked session, and clicking them does nothing;
  - Left, Right, Home and End seek when the seek bar has focus; Space, Up and Down still play and
    solo;
  - UIA finds a "Position" slider and setting its value seeks;
  - soloing doesn't change the seek bar; a silent channel's row shows a flat line;
  - resizing the window redraws the waveforms without reading the session again (the log shows one
    scan); at 800 × 560 the rows hide their waveforms, at 1600 × 1000 they show them;
  - at 100 % and 150 % scaling, and in light mode.
- A generated session with markers shows them on the seek bar, and a click on one lands on it.
- From an SD card or card reader, the waveforms of the largest example session are complete within
  a few seconds, and playback starts without a gap.

## 7. Not in this plan

- **Reading every sample**, and a cache on disk for it. Not needed at these sizes (§3.3).
- **Refining from playback** (W10): what the player reads isn't fed back into the waveforms.
- **Zoom**, selections, loops, scrubbing (W11), mouse wheel seeking, Page Up/Down (W13).
- **Markers on the row waveforms** (W9).
- **A waveform on the Merge tab**, which has no player.

## 8. Risks

| Risk | Response |
|---|---|
| 8192 small reads are slow on some SD cards | Coarse to fine, so the shape shows early; measure in step 5. If too slow, fall back to 1 piece of 512 frames per column (2048 reads, same data) for sessions on removable drives |
| The approximation misses short loud moments | 4 pieces per column (W10); fine for an overview; step 5 checks it against a DAW |
| The seek bar (64 px) and row waveforms cost the lists room | The bar takes about 36 px more than today: about one row less in each list at 800 × 560. Check at the minimum size; rows hide their waveforms when narrow (W8) |
| The custom seek bar is worse for accessibility than the Fluent slider | Declare the same slider role, values and actions; check with UIA, and with Narrator once |
| The software renderer (no OpenGL) is slow with 33 images | Each only copies a small mask; test with `SLINT_BACKEND=winit-software` |
| The name field gets too narrow next to a row waveform | A minimum width for the name; the waveform hides before the name shrinks below it |
