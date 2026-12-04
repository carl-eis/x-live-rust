# 01: X-Live Rust, phased implementation plan

## 0. Progress

As of 2026-12-04. Phases 0 to 10 are merged to `master`.
The latest release is v0.7.0 (2026-12-04): PR #13 gives the exe and its window the app's logo as
their icon, and PR #12 updates the README screenshots. v0.6.1 (2026-12-04) brought PR #11, a fix
that keeps the lists and the Export options at the top of their panels in a tall window (Phase 10,
fixed after v0.6.0). v0.6.0
(2026-12-04) brought PRs #9 and #10, a channel setup per recording, a stereo chain button, a stop
button in the player, and row waveforms drawn off the UI thread. Merge is still marked untested on
a console.

| Phase | State |
|---|---|
| 0. Scaffold | **Built and checked locally.** Merged. On GitHub, format, clippy and tests passed; the release build was still running when this was written. |
| 1. Format library | **Built and checked locally.** Merged. |
| 2. Split engine | **Built and checked locally.** Merged. |
| 3. Split tab | **Built and checked locally**, except opening the files in a DAW. Merged. |
| 4. Scene names | **Built and checked locally**, except on a real `.scn` file from the console. |
| 5. Merge | **Built and checked locally. Not done:** the X32 hasn't loaded a merged session yet. |
| 6. Console checks and release | **v0.1.0 released** on 2026-12-03, with merge marked untested. **Not done:** every console check (`02-console-checks.md`). |
| 7. Playback | **Built and checked locally**, on a 48 kHz sound output only. Merged (PR #5) and **released in v0.2.0** on 2026-12-03, with merge still marked untested. |
| 8. Workflow | **Built and checked locally**, except opening a project in REAPER and listening to dither. Merged (PR #6) and **released in v0.3.0** on 2026-12-04, with merge still marked untested. |
| 9. Waveforms | **Built and checked locally**, except from an SD card and with a screen reader. Planned in `05-waveform-seek-bar.md`. Merged (PR #7) and **released in v0.4.0** on 2026-12-04, with merge still marked untested. |
| 10. New design | **Built and checked locally**, except with a screen reader and Windows' own 150 % setting. From `designs/X-Live Rust — friendlier UI.pdf`. Merged (PR #8) and **released in v0.5.0** on 2026-12-04, with merge still marked untested. |

**Phase 0, checked:** format, clippy, the one test (logging) and the release build pass. The release
exe opens its window; both tabs, About and Quit work; it writes its log file. The exe is 14.5 MB, and
no Visual C++ runtime DLL names were found in it.

**Phase 0, not checked:** the CI release build, "Open logs folder", the startup error box, light
mode, and running on a PC without Rust. The app has no icon of its own yet.

**Phase 1, checked:** the "Done when" list, including the ignored test on all 9 example recordings:

```powershell
$env:XLIVE_TEST_DATA = 'D:\Audio Production\XLive Recordings\X_LIVE'
cargo test -p xlive-core console_recordings_match -- --ignored
```

**Phase 1, choices made:**
- A take file that follows the last one listed in `SE_LOG.BIN` makes the session "damaged", so its
  audio can't be dropped silently.
- The WAV writer writes integer formats only. Float is only read (for merge).
- Session names are limited to printable ASCII.

**Phase 2, checked:**
- The "Done when" list. The 24-bit samples of all 16 channels of `5D094CD5` match both the C tool and
  an independent Python script. The C tool was built with gcc in WSL, with a small header that stands
  in for the Windows-only names. It opens `SE_LOG.BIN` for writing, so it only got a copy.
- All 9 example sessions (2.7 GB) split in about 2 seconds on this PC. To write
  them somewhere for a comparison:

```powershell
$env:XLIVE_TEST_DATA = 'D:\Audio Production\XLive Recordings\X_LIVE'
$env:XLIVE_TEST_OUTPUT = 'E:\split-test'
cargo test --release -p xlive-core console_recordings_split -- --ignored
```

**Phase 2, not checked:** speed on a hard disk or from an SD card, a real output over 4 GB, and a real
full or FAT32 drive (only the error texts are tested).

**Phase 2, choices made:**
- A session that fails doesn't stop the others. The summary says what happened to each.
- The free space check counts every selected channel, also with "skip silent" on, because silent files
  are only deleted at the end. It covers the whole run, so it can refuse a run that would have fitted.
- A channel without a name gives `01.wav`, or `Ch 01.wav` without numbers.
- "Stereo with next" on a session's last channel gives a mono file and a note.
- Markers past the end of the session are left out, with a note.

**Phase 3, checked** in the release build, driven through Windows UI Automation:
- All 9 sessions split in one run. The window answered within 26 ms throughout. `5D104E80` is reported
  as all silent.
- Python's `wave` module reads all 43 files.
- The setup and a preset survive a restart. Saving, replacing, choosing and deleting a preset work.
- Rename, on a copy: only name bytes change, a name that is too long is refused, and a read-only file
  is explained.
- Cancel and quitting during a split leave no `.part` files and keep the finished sessions.

**Phase 3, not checked:** opening the files in a DAW, the Browse buttons, a real write-protected card,
light mode, and the smallest window size.

**Phase 3, choices made:**
- Sessions and channels are side by side, not stacked as in §4, so both lists are long enough.
- A settings file that can't be read is copied to `config.json.bad`, and the app starts with defaults.

**Phase 4, checked:**
- Tests on hand-written scene lines based on the upstream README: quoted, empty and unquoted names,
  names with spaces, a missing closing quote, other `/ch/NN/config...` parameters, numbers outside
  1 to 32, a BOM and Windows line ends. Mapping by source as the C tool does it, including a swapped
  pair and channels the scene doesn't describe.
- In the release build, driven through Windows UI Automation: **Names from scene...** fills the
  table from a hand-written scene and explains the mapping, naming each channel matched by source.

**Phase 4, not checked:** a real `.scn` file exported from the console (§7).

**Phase 4, choices made:**
- An empty name in the scene stays empty in the table, so the file is named by its number (`03.wav`,
  or `Ch 03.wav` without numbers), as for any unnamed channel. The plan said `Ch 01`; with numbered
  file names that would have given `01_Ch 01.wav`.
- Names are taken as they are; the console already limits them to 12 characters.
- Only the names change. Which channels are extracted, and the stereo pairs, stay as they were.
- The note about routing is in the message shown after loading, not on the tab.
- If a channel appears twice in a file, the first line counts.

**Phase 5, checked:**
- Each row of §2.5 has a test: channels filled up to 8, 16 or 32 and more than 32 refused; mixed
  and unsupported sample rates refused; 16-bit widened, 32-bit integer and float reduced, float
  clipping counted, 8-bit refused; padding to the longest file and to whole 32 KB blocks, empty
  files refused; takes divided with a lowered take size, and more than 256 refused; the exact take
  header and `SE_LOG.BIN`; folder and file names; session names; markers sorted, more than 100 and
  past the end refused. The self-check rejects 8 kinds of damage, including a changed byte in the
  JUNK filler, a lower-case file name and an extra file.
- **The output matches `X32Wav_Xlive.c` byte for byte**, apart from the differences listed in §2.5.
  A unit test compares with a fixture worked out from its source. The real C tool, built with gcc
  in WSL, merged 5, 16 and 27 generated files with a name and markers, and an ignored test found
  our `SE_LOG.BIN` and take identical to its output:

```powershell
# XLIVE_C_SESSION: a session the C tool wrote; its parent holds ch_1.wav onwards.
$env:XLIVE_C_SESSION = 'C:\path\to\inputs\5D8390A9'
cargo test -p xlive-core c_tool_session -- --ignored
```

- Splitting a generated session (16 channels, 3 takes, a stereo pair, markers) and merging the
  result gives the same samples and markers.
- On real data, in the release build through UI Automation: the 16 files split from `5D094B71`
  were added with **Add files...**, named, given markers and merged, with the offer to use an
  `X_LIVE` folder. The new take has exactly the console's audio bytes and header apart from the
  JUNK filler, and `SE_LOG.BIN` the same channels, rate, take size and length. The settings kept
  the output folder.

**Phase 5, not checked:** the X32 loading a merged session (Phase 5 isn't done until it does),
multiple takes against the C tool (that needs over 4 GB of output), speed on large inputs, a real
full drive, input files over 4 GB, and in the GUI: **Remove**, **Up**, **Down**, **Load file...**
and the output **Browse** button.

**Phase 5, choices made:**
- The session is built in `<ID>.part` in the output folder. An ID is skipped if either `<ID>` or
  `<ID>.part` exists. Each take is flushed to the card before the self-check.
- The self-check is stricter than the reader: our takes must have exactly our JUNK filler.
- Markers are rounded to the nearest frame. The C tool truncates; rounding makes `markers.txt`
  from a split give back the same frames. Markers must be before the end of the padded session.
- Only mono and stereo files are accepted; 8-bit is refused (D8 lists 16, 24 and 32-bit).
- Files added together are sorted by name, with numbers in numeric order (`ch_2` before `ch_10`),
  because the file dialog doesn't keep the order they were clicked in. Up and Down change it.
- The `X_LIVE` offer has three answers: use `X_LIVE` inside, use the folder as chosen, or cancel.
- The session ID is the local time when **Merge** is pressed.
- The file headers are read on the UI thread when files are added; the audio is only read by the
  merge job.
- Until the first console check passes, the Merge tab says that merged sessions are untested.

**Phase 6, done:**
- `.github/workflows/release.yml`: on a `v*` tag it checks the tag against `Cargo.toml`, tests,
  builds, checks the exe names no Visual C++ runtime DLL (this check passes on the local build),
  and attaches `xlive-rust.exe` to the release. It ran for `v0.1.0`: every step passed, and the
  exe (16.7 MB) is attached to the release.
- `.claude/commands/release.md`, adapted from `../rtsp-rust`. It stops before releasing while the
  first console check isn't recorded as passed.
- The README: usage, screenshots (of generated demo sessions), limits, SmartScreen, licence and
  credits.
- `02-console-checks.md`: the console checks to do, with room for the results.
- Release `v0.1.0` (2026-12-03), at the merge of PR #4. You chose to release before any console
  check, so the release notes say that merged sessions are untested on a console.

**Phase 6, not checked:** every console check, and running the released exe
on a PC without Rust or the Visual C++ redistributable.

**Phase 7, checked:**
- Tests on generated sessions: reading across three takes, seeking, stopping at the end, changing
  44.1 kHz to 48 kHz, mixing a pair, a single channel and both together, and which channels pair up.
- In the release build, through UI Automation, on the example recordings: **Play** starts a
  session and the time moves with the clock; +10 s, Pause, Play, Stop, a click near the end of the
  seek bar, playing to the end and playing again from the start; ticking and unticking channels
  while playing; switching to another session; **Close**; quitting while loaded. The log shows the
  sound output was used (48 kHz, 2 channels) and no errors.

**Phase 7, released:** `v0.2.0` (2026-12-03), at the merge of PR #5. You again chose to release
before any console check, so the release notes say that merged sessions are untested on a console.

**Phase 7, not checked:** listening by ear (the checks show that the sound card took the audio, not
how it sounded), a 44.1 kHz session or sound output on real hardware, a sound output with more than
two channels, unplugging the output while playing, dragging the seek bar with the mouse, the
**Listen** list and the volume slider in the GUI, and playing from an SD card.

**Phase 7, choices made:**
- **Play** is a button on each session row; the loaded row is highlighted. One session plays at a
  time, and choosing another replaces it.
- **Listen** plays the ticked channels of the channel table (the default), or any single channel
  or stereo pair. Single channels play in the middle, pairs left and right. Several are turned down
  by 1/√n so the sum clips less; the output is then clipped at full scale.
- Audio is changed to the sound output's own rate with linear interpolation. Good enough to
  check a recording, not for judging its sound.
- A reader thread reads and mixes about 0.4 s ahead; the sound card's callback only takes from that
  queue. A seek or a change of channels drops what was read ahead, so it is heard at once.
- The sound output is paused when playback is paused, so it doesn't keep Windows awake.
- The volume slider is squared (80 % is about -4 dB) and isn't saved.
- The default Windows output is used, as it is when playback starts; there is no device choice.

**Phase 8, built:** the workflow items of `03-improvement-suggestions.md` §4, except §4.9:
- §4.1 a peak meter on each channel row, from a quick scan and from playback, with "silent" on the
  rows "skip silent" will leave out;
- §4.2 a solo button (**S**) on each row, moved with Up and Down;
- §4.3 keyboard shortcuts (Space, Up, Down, Ctrl+O, F5, Ctrl+Enter, Esc), in tooltips and About;
- §4.4 rows no ticked session has are dimmed;
- §4.5 the player bar is one line until a session is loaded;
- §4.6 the Merge list: next steps no longer red, rows striped instead of dimmed, a hint in the empty
  list;
- §4.7 a REAPER project per split session;
- §4.8 TPDF dither for 16 and 8-bit output, on by default.

**Phase 8, checked:**
- Unit tests: dither stays within one step and keeps the average, saturates at full scale, and leaves
  24 and 32 bits alone; the same seed gives the same noise; the level scan is exact on a short
  session and samples a long one, and stops when cancelled; the renderer's peaks; the REAPER text,
  its quoting, a project named like a numbered folder, and silent files left out of it; a 16-bit
  split with dither stays within one step of the plain one; old settings files get the new defaults.
- The release build, driven through Windows UI Automation on the example recordings, with
  `config.json` backed up and restored: the levels showed for the first ticked session, and
  channels 5 and 8 of `5D094CD5` showed as silent, as the split then skipped them (-92 and
  -98 dBFS). Solo by click and by Up and Down; Space paused. Ctrl+Enter split one session with a
  REAPER project, and Esc closed the summary. On the Merge tab, Ctrl+O added six files through the
  file dialog, the rows were striped, and Down moved the selection. The window at its minimum size.

**Phase 8, released:** `v0.3.0` (2026-12-04), at the merge of PR #6. You again chose to release
before any console check, so the release notes say that merged sessions are untested on a console.

**Phase 8, not checked:** opening a project in REAPER (it isn't installed here), listening to
dithered output, the level scan from an SD card, and a screen reader.

**Phase 8, choices made:**
- The levels are of one session, the one in the player or else the first ticked one, because the
  table is shared by all ticked sessions. The line under the table names it.
- The quick scan reads all of a session up to 256 × 4096 frames (about 22 s at 48 kHz), and that
  many evenly spaced pieces of a longer one (at most 64 MB for 16 channels). Playing raises the
  levels to what was heard. So "silent" is a good guess on a long session, not a promise; the split
  still measures every sample.
- A stereo pair is marked silent only if both sides are, as the split does.
- Solo uses the same sources as **Listen**: soloing the left channel of a pair plays the pair.
  Clicking **S** takes the keyboard focus from a name field, so Up and Down then move the solo.
  In a text field the keys stay with the field. There is no mute: unticking a channel already
  takes it out of "Ticked channels".
- "Stereo with next" became **Stereo**, to make room for the solo button and the meter. Its
  accessible label still says "with next".
- The REAPER project is off by default, and its tracks are named like their files. Files are
  referred to by name, so REAPER finds them next to the project.
- Dither is on by default and only changes 16 and 8-bit output. Each file has its own noise,
  seeded by its position, so a split gives the same files every time.
- Dropping files on the window isn't possible: the winit backend of Slint 1.18 doesn't pass
  dropped files on.
- §4.9 (a recording that continues on a second card) needs a real example first.

**Phase 9, built:** the waveform seek bar and the row waveforms of `05-waveform-seek-bar.md`, with
all of its decisions W1 to W13. `overview.rs` in the core replaces `scan_levels`: one scan feeds the
seek bar, the row waveforms and the level meters.

**Phase 9, checked:**
- Unit tests: a short session is read whole across 3 takes, with a column over a take boundary, and
  its levels are exact; a long one is read in 4 pieces per column, every column is read and no value
  exceeds the true one; an hour of 16 channels stays within 1 M frames; the coarse-to-fine order,
  and a mask without gaps after the first round; cancelling keeps the columns read, and a second
  scan carries on; merging two scans; the masks: size, mirroring, two tones, stretching and merging
  columns, all channels against one, the 30 dB limit, and silence as a flat line.
- On the 9 example recordings (`console_recordings_overview`), every column of every channel read
  whole and compared: the quick peak was within 6 dB of the true one in 98.4 % of the columns louder
  than -50 dBFS (67386 of 68472), never above it. Scans took 40 ms to 1 s each from the hard disk.
  The first session's waveforms go flat at 32 s of 44: its samples there peak at 3 of 65535, so the
  recording really is silent.
- The release build, driven through Windows UI Automation on the example recordings, with
  `config.json` backed up and restored: the waveforms were complete 0.4 s after **Play**; a click
  at 90 % sought there; a drag moved the time, and the audio only on release; Left, Right, Home and
  End sought with the seek bar focused, while Space still paused and Down still soloed; UIA found a
  "Position" slider and `SetValue(100)` sought to 100 s; a click on a row waveform sought there and
  left the solo alone; with no session loaded, the rows showed the first ticked session and a click
  did nothing; silent channels showed a flat line; soloing didn't change the seek bar. On a copy of
  a session with 3 markers added, they showed, and a click 2 px from one landed on it exactly
  (12.000 s), one 15 px away didn't. The rows hid their waveforms at 800 × 560 and showed them at
  1280 and 1600 wide. Resizing didn't scan again (one log line per session). Also at 150 %
  (`SLINT_SCALE_FACTOR`) with the software renderer, and with the light Fluent style.

**Phase 9, released:** `v0.4.0` (2026-12-04), at the merge of PR #7. You again chose to release
before any console check, so the release notes say that merged sessions are untested on a console.

**Phase 9, not checked:** the scan from an SD card or card reader (§8 of `05` has the fallback if
it is slow), comparing the waveforms with a DAW (the numeric comparison above stands in for it),
Narrator, and Windows' own 150 % setting and light mode (the checks used Slint's scale factor and a
build with the light style).

**Phase 9, choices made:**
- The scan sends what it has at most 10 times a second; the UI thread merges it with what it had,
  so a scan stopped for another session carries on later from where it was.
- Markers are amber, like the solo button, and drawn on whole pixels so a 1 px line keeps its
  colour. The playhead is a 1 px line in the text colour.
- Every row's waveform reports its size and Rust ignores the repeats, rather than only the first
  row: the list is virtualised, so the first row may not exist.
- The row waveforms hide below a channel list 500 px wide: 80 px for the waveform and 120 px for
  the name, besides the other columns.
- A marker within 4 px of a click is snapped to by Rust (`PlayerState.snap`), since Slint functions
  can't loop over a list.

**Phase 10, built:** the design in `designs/X-Live Rust — friendlier UI.pdf`, except that the
waveforms keep their drawing (§4 of `05`) and only take the new colours.
- A header with the app's name, a switch between **Split recordings** and **Merge files**, and
  **Keyboard shortcuts** and **Help** (Open logs folder, About) in place of the menu bar. File >
  Quit is gone: the window's close button does the same.
- One dark theme with an amber accent, drawn by the app's own controls in `ui/common.slint`
  (buttons, tick boxes, switches, text fields, a drop-down, icons as `Path`s). The few standard
  widgets left (scroll bars, the summary's text, the name dialog's field) use the dark Fluent style.
- Split: the folder in a bar of its own, then three numbered steps side by side. **Pick
  recordings**: cards grouped by day, untitled ones in italics, a pencil to rename and a round play
  button that pauses the loaded one. **Name your channels**: quick names, a pill between two
  channels to pair them as stereo, a headphone solo button, the level as a bar with "Peak -23 dB",
  silent channels moved to a box with **Show them**, and channels past the ticked recordings
  hidden. **Export**: the bits as four segments with a line about each, switches for the options,
  **You'll get** with the folders and files the split makes, and the Split button, which turns into
  the progress bar and Cancel while a job runs.
- The player bar at the bottom: back and forward 10 s round a large play button, the recording's
  name and date, the waveform, **Listen to**, the volume, and a close button.
- Merge: the warning as a banner, then **Add WAV files** (rows with a drag handle, the channel, the
  folder and format, the length, and up, down and remove), **Session details** and **Save to the SD
  card**, and a line under the files with what the session will be.

**Phase 10, checked:**
- Unit tests for the new date texts; all tests, format and clippy pass.
- The debug and release builds, driven through Windows UI Automation and the real mouse on the
  example recordings, with `config.json` backed up and restored: 9 recordings in 6 day groups;
  Play loaded King of Kings, the levels followed it ("the recording that's playing"), the seek bar
  and the rows drew the played part in amber, and the card's button paused; two quick names filled
  the highlighted channel; the pill paired 1 and 2, the right side showed "Right side of 01", and
  **You'll get** said "5 files (1+2 as one stereo file), 10 silent channels left out", as in the
  design; **Show them** put the silent rows back; a split of one recording wrote its 6 files and
  skipped the 10 silent channels; on the Merge tab, six files went in through the file dialog, and
  dragging the last one's handle to the top made it channel 1; the Help menu opened.

**Phase 10, released:** `v0.5.0` (2026-12-04), at the merge of PR #8. You again chose to release
before any console check, so the release notes say that merged sessions are untested on a console.

**Phase 10, not checked:** Narrator, Windows' own 150 % setting, and the window at its smallest
size (1040 × 640) beyond a look: the Export options scroll there.

**Phase 10, fixed after v0.6.0:** in a window taller than the lists (maximised on a 1440 px screen,
say), the recording cards, the channel list and the Export options were spread out over their
panel's height: the cards drifted apart, the silent-channels box grew to fill the rest of step 2,
and the Export options moved far apart
([before](images/split-maximised-before.png)). Each list in a `ScrollView` is now a `VerticalLayout`
with `alignment: start`, so it keeps its own height at the top of the panel and the spare space
stays below it ([after](images/split-maximised.png)). The Merge tab's file list got the same fix.
Checked maximised at 2560 × 1440, master against the fix, on the example recordings with a demo
config. The Merge tab's list was not looked at with files in it.

**Phase 10, choices made:**
- 8-bit stays as a fourth segment of **File quality**, though the design shows three: dither still
  mentions 8-bit, and a preset or old settings may ask for it.
- **Stop** is gone from the player, as in the design (Home goes to the start); **Close** stays, as a
  small cross, because closing the player gives the levels back to the first ticked recording.
- The source is no longer typed in: **Change folder** chooses it, as in the design.
- Pills are offered between channels 1 + 2, 3 + 4 and so on, and wherever a pair already starts,
  so presets with a pair such as 2 + 3 still show it.
- Quick names go to the channel whose field was clicked last, or else the first one without a name;
  the highlighted row shows which. After a quick name, the next channel in the table is highlighted.
- Markers on the waveform are blue now, since the played part is amber.
- The app's own `Field` (a `TextInput`) replaces `LineEdit` in the tabs, so the fields match the
  design. The name dialog keeps `LineEdit`, for its select-all.
- `FlexboxLayout` (new in Slint 1.18) wraps the quick names and the silent channel numbers.

**Open question:** should merge convert sample rates? The plan refuses files that don't match (§2.5).

## 1. Goal

A basic Windows GUI app, written in Rust, for recordings made by the X-Live SD card expansion of
the Behringer X32 / Midas M32. It has two jobs:

- **Split:** turn X-Live sessions (8, 16 or 32 channel WAVs) into one WAV per channel or stereo
  pair. Replaces `X32Xlive_Wav.c`.
- **Merge:** turn separate WAVs into a session the X-Live card can play. Replaces
  `X32Wav_Xlive.c`.

Both C programs are in `sources/X32-Behringer/`. The project scaffold comes from `../rtsp-rust`.

**Not in version 1:** a command line, Linux or macOS builds, an installer, resampling (merge),
REAPER marker export, and joining a recording that continues on a second SD card. Audio playback
was also left out at first; Phase 7 adds it to the Split tab.

### 1.1 Decisions from the interview

| # | Decision |
|---|---|
| D1 | **Keep the X-Live format; redesign the workflow.** Matching the C tools' options or output byte for byte is not a goal. The exception is the session layout that merge writes (D15). |
| D2 | **Windows only.** Avoid needless OS-specific code, but don't build or test elsewhere. |
| D3 | **GUI only.** All logic lives in a library crate, so a CLI could be added later. |
| D4 | **Split in batches.** Open an `X_LIVE` folder or a single session, list the sessions, tick several, split in one run. |
| D5 | Split options: choose and name channels, names from a scene file, 8/16/24/32-bit output (default 24), skip silent channels, stereo pairs. |
| D6 | **One output folder per session**, named by date and time, plus the session name if it has one. |
| D7 | Outputs over 4 GB use **RF64**; smaller ones are plain WAV. |
| D8 | **Flexible merge input:** any file names, 16/24/32-bit, mono or stereo (a stereo file fills two adjacent channels). Short files are padded with silence. Mixed sample rates are refused. This is about input only; output is always strict (D15). |
| D9 | Markers: enter or load them when merging; when splitting, export them as **cue points** in the WAVs and as **`markers.txt`** (seconds). |
| D10 | An existing session can be renamed (writes to `SE_LOG.BIN`). |
| D11 | **Named presets** for channel setups; the last setup is restored at start. |
| D12 | Name: **X-Live Rust** (`xlive-rust.exe`; crates `xlive-core` and `xlive-app`). |
| D13 | Licence: **GPL-3.0-or-later**, crediting Patrick-Gilles Maillot. Slint is used under its GPLv3 option. |
| D14 | Delivery: **one portable exe** on a GitHub release. |
| D15 | **Merged sessions must be fully compatible with the X32**, so the console can load and play them from the card. Merge writes only the strict format that `X32Wav_Xlive.c` writes (§2.5). Input that doesn't fit is converted, or refused with a reason. No option can produce anything else. |

### 1.2 Defaults chosen without asking

Change any of these before the phase that uses them.

- Silence threshold: a peak of **-70 dBFS**, adjustable (the measurements are in §2.3).
- File names get a channel number by default: `01_Kick.wav`, and `05-06_Keys.wav` for a pair. The
  number can be switched off.
- Merge also accepts 32-bit float, which many DAWs export. Values outside ±1.0 are clipped, and the
  app reports how many.
- Reducing to 16 or 8 bits rounds and saturates. No dither in version 1.
- Existing output is never overwritten. If a session's folder exists, the new one gets ` (2)`.

## 2. The X-Live format

All integers are little-endian. "Confirmed" means checked against the 9 example sessions in
`D:\Audio Production\XLive Recordings\X_LIVE`.

### 2.1 Session folder and `SE_LOG.BIN`

The folder name is 8 hex digits holding a FAT-style timestamp:
`(year-1980)<<25 | month<<21 | day<<16 | hour<<11 | minute<<5 | second/2`.
For example, `5D094B71` is 2026-08-09 09:27:34. The folder holds `SE_LOG.BIN` and takes named in
hex: `00000001.WAV`, ... `00000009.WAV`, `0000000A.WAV`.

`SE_LOG.BIN` is 2048 bytes (confirmed):

| Offset | Size | Content |
|---|---|---|
| 0 | 4 | Session ID (same value as the folder name) |
| 4 | 4 | Channels: 8, 16 or 32 |
| 8 | 4 | Sample rate: 44100 or 48000 |
| 12 | 4 | Session ID again |
| 16 | 4 | Number of takes |
| 20 | 4 | Number of markers |
| 24 | 4 | Length in frames (one sample for every channel) |
| 28 | 256 × 4 | Size of each take in 32-bit samples, all channels counted (data bytes / 4) |
| 1052 | 125 × 4 | Markers as frame positions; at most 100 are used |
| 1552 | 16 | Session name, NUL padded; empty if unnamed |
| 1568 | 480 | Zeros |

### 2.2 Take files

Each take has a 32 KB header, then interleaved audio (confirmed):

| Offset | Content |
|---|---|
| 0 | `RIFF`, file size - 8, `WAVE` |
| 12 | `fmt `, 16, PCM (1), channels, rate, bytes/s, block align, 32 bits |
| 36 | `JUNK`, 32716 |
| 504 | Inside the JUNK area: a second `data`, data size |
| 32760 | `data`, data size |
| 32768 | Samples: 24 bits in the top 3 bytes of each 32-bit word, low byte 0 |

- The data size is a multiple of 32 KB.
- The C merge tool caps a take at `0xFFFF0000` data bytes. That value is a whole number of frames
  for 8, 16 and 32 channels.

The second `data` header at offset 504 is in all 9 console recordings and in the C merge tool's
output, so merge always writes it. The rest of the JUNK area doesn't seem to matter: the C tool fills
it with spaces, and the console leaves zeros or leftover data there. Merge uses spaces, like the C
tool. Readers must skip JUNK by its size, not search for `data`.

### 2.3 What the example recordings cover

All 9 sessions are 16 channels, 48 kHz, single-take, with no name and no markers. They range from
104 MB to 904 MB.

Peak levels per channel:

| Channels | Peak |
|---|---|
| Clearly in use | -38 dBFS or louder (the quietest was -34) |
| Quiet or unused | -78 to -99 dBFS |

So -70 dBFS separates the two groups in these files. In `5D104E80` every channel is below
-88 dBFS, so "skip silent" would write nothing. The app must report that rather than look broken.

**Not covered by real data:** multiple takes, 8 or 32 channels, 44.1 kHz, markers, names and scene
files. These need generated fixtures, plus the console checks in Phase 6.

### 2.4 C behaviour we deliberately change

| C tools | X-Live Rust |
|---|---|
| 8-bit output is written as signed samples | Unsigned, as WAV requires |
| Most read and write errors are ignored | Every error is reported with its file name |
| Sizes over 4 GB wrap around | RF64 |
| Merge drops up to 32 KB of audio at the end | Pad with silence to the next 32 KB boundary |
| Merge records the untrimmed length in `SE_LOG.BIN` | The length matches the audio written |
| Merge builds the session ID from UTC | Local time |
| The window is blocked while working | Background thread with progress and Cancel |
| Split follows take files until one is missing | Check takes against `SE_LOG.BIN`; a missing take is an error |

### 2.5 Strict output rules for merge

These rules come from `X32Wav_Xlive.c`, checked against the console recordings where possible. Every
merged session must meet all of them.

| Item | Rule | Input that doesn't fit |
|---|---|---|
| Channels | 8, 16 or 32 | Converted: silent channels fill up to the next size. More than 32 is refused. |
| Sample rate | 44100 or 48000, the same for all files | Refused; version 1 does not resample |
| Samples | PCM, 24 bits in the top 3 bytes of a 32-bit word, low byte 0 | Converted: 16-bit is widened; 32-bit integer and float are reduced to 24-bit. Other formats are refused. |
| Length | Equal for all channels; audio in each take a multiple of 32 KB | Converted: padded with silence. Empty input is refused. |
| Take size | At most `0xFFFF0000` data bytes, at most 256 takes | Converted: divided into takes. More than 256 is refused. |
| Take header | The exact 32 KB layout in §2.2, including both `data` headers | Always written by the app. No RF64, cue points or other chunks. |
| Names | Folder: 8 upper-case hex digits. Files: `SE_LOG.BIN`, and `00000001.WAV` onwards in hex | Always written by the app |
| `SE_LOG.BIN` | The exact 2048-byte layout in §2.1, with values that match the takes | Always written by the app |
| Session name | At most 16 ASCII characters, or empty | Refused until corrected |
| Markers | At most 100, in order, inside the session | Sorted; otherwise refused |

- **Where our output differs from the C tool's:** padding instead of trimming, a matching length in
  `SE_LOG.BIN`, and local time (§2.4). The C tool writes `.wav` by default; we write `.WAV`, like the
  console. All of these stay within the format the console itself records.
- **Location:** the console recordings sit in a folder named `X_LIVE`. If the chosen output folder has
  another name, the app offers to use an `X_LIVE` folder inside it.
- **Self-check:** before a merged session gets its final name, the app reads it back and checks its
  headers, sizes, names and `SE_LOG.BIN` against this table. If the check fails, the session is
  removed and the error shown.

## 3. Architecture

```
x32-sd-splitter-rust/
  Cargo.toml              workspace, shared versions and lints (from rtsp-rust)
  crates/
    xlive-core/           no GUI code
      src/
        session.rs        session ID, SE_LOG.BIN read/write, folder scan, rename
        wav/              chunk reader, WAV/RF64 writer, cue points, X-Live take header
        sample.rs         sample format conversion
        split/            split job: the files to write, the copying, the report
        merge/            merge job: input inspection, plan, writing, self-check
        playback.rs       a session as stereo audio: reading, mixing, sample rate change
        scene.rs          channel names from .scn files
        markers.rs        marker text parsing and writing
        names.rs          safe, unique Windows file names
        config.rs         settings and presets (JSON, atomic save)
        job.rs            progress, cancel flag
        logging.rs, paths.rs
        fixtures.rs       generated sessions, for tests only
    xlive-app/            binary `xlive-rust`
      src/main.rs, src/ui/{mod,app,split_tab,merge_tab,player,files,message}.rs
      ui/{app,split,merge,player,dialogs,common}.slint
  docs/
  sources/                upstream C code, git-ignored
```

**Jobs.** A job runs on one `std::thread`. It takes a plain settings struct, an `AtomicBool` for
cancelling and a progress callback. The UI receives progress through
`slint::invoke_from_event_loop`, at most about 10 times a second. Tokio is not needed.

**Reading and writing.** Split reads blocks of whole frames, a few MB at a time, de-interleaves
them in memory, and writes each output through its own buffer. Files are never loaded whole.

**Unfinished output.** Split writes `*.part` files and renames them when the session finishes.
Cancel or an error removes that session's partial output. Sessions already finished are kept.

**Source safety.** Split opens the source read-only. Only Rename writes to it.

**Crates:** `slint` and `slint-build` (~1.18), `rfd`, `anyhow`, `thiserror`, `serde`, `serde_json`,
`directories`, `chrono`, `fs4` (free disk space), `tracing`, `tracing-subscriber`,
`tracing-appender`, `winresource`, `cpal` (sound output, Phase 7; WASAPI, so no extra DLLs), and
`tempfile` for tests. WAV code is written by hand: we need
RF64, cue points and the X-Live header, and the parts we use are small.

### 3.1 What to take from `../rtsp-rust`

| Take | From | Change |
|---|---|---|
| Workspace, lints, release profile | `Cargo.toml`, `clippy.toml`, `rustfmt.toml`, `rust-toolchain.toml` | Only the crates above; version 0.1.0; add the licence |
| Static C runtime | `.cargo/config.toml` | Drop the Opus and CMake settings |
| Dev tasks | `mise.toml` | Keep `fmt`, `lint`, `test`, `ci` |
| Build script, manifest | `crates/rtspcam-app/build.rs`, `res/app.manifest` | New names; keep DPI and long-path settings |
| Startup and fatal error box | `crates/rtspcam-app/src/main.rs`, `src/ui/mod.rs` | Drop cameras, headless, tray, single instance |
| Widgets, message sheet, file dialogs | `ui/common.slint`, `ui/dialogs.slint`, `src/ui/message.rs`, `src/ui/files.rs` | Add folder pickers |
| Settings store, paths, logging | `rtspcam-core/src/config/{store,migrate}.rs`, `paths.rs`, `logging.rs` | No file watching, no secrets; use `CopyThenRename` |
| CI and release | `.github/workflows/*.yml`, `.claude/commands/release.md` | Windows only; attach the exe, no installer |

Leave out the platform, engine, IPC, pipeline, vcam, ONVIF, audio and Discord crates.

## 4. User interface

One window with two tabs, in a dark theme with an amber accent (Phase 10; the design is
`designs/X-Live Rust — friendlier UI.pdf`, and the sketches below are the layout before it). The
Split or Merge button shows the progress, the current file and Cancel while a job runs. One job runs
at a time.

**Split tab**

```
Source  [D:\...\X_LIVE                     ] [Browse]
 [x] 2026-08-09 09:27:34   16 ch  48 kHz  00:44   (unnamed)   [Rename]
 [x] 2026-08-09 09:30:02   16 ch  48 kHz  00:39   (unnamed)

Preset  [Sunday band v] [Save as] [Delete]      [Names from scene...]
 Ch  Extract  Solo  Name            Level      Stereo
  1   [x]     [S]   Kick            [-12 dB]   [ ]
  5   [x]     [S]   Keys            [-18 dB]   [x]
  6    -            (right of 5)    [-19 dB]
  7   [x]     [S]                   [silent]   [ ]
Levels of 2026-08-09 09:30:02, from a quick scan

2026-08-09 09:30:02                     Listen [Ticked channels v]  Volume [---o-]
[Play] [Stop] [-10 s] [+10 s]   0:15 [========o----------------] 0:39      [Close]

Output [E:\Multitracks] [Browse]
Bits [24 v]  [x] Dither  [x] Number file names  [x] Export markers  [ ] REAPER project
[x] Skip silent channels below [-70] dBFS
[ Split 2 sessions ]
```

- The channel setup applies to every ticked session. Rows beyond a session's channel count are
  ignored for that session and listed in the summary.
- With "skip silent" on, a stereo pair is kept if either side has signal.
- The finish summary lists each session's files, skipped channels, warnings and elapsed time.
- Each session row has **Play**, which loads it into the player bar (Phase 7).
- Each channel row has a solo button and a level meter (Phase 8).

**Merge tab**

```
[Add files...] [Remove] [Up] [Down]
 Ch    File             Format          Length
 1     kick.wav         24-bit mono     03:12
 2-3   keys.wav         24-bit stereo   03:10  (padded 2 s)
Session size: 8 channels, 48 kHz, 03:12
Session name [Sunday        ] (16 characters)
Markers (seconds) [1.2, 15, 63.5        ] [Load file...]
Output  [E:\X_LIVE] [Browse]      [ Merge ]
```

- Channels follow list order. Unused channels, up to the next of 8, 16 or 32, are silent.
- Each file shows what will be converted, for example `16-bit -> 24-bit`.
- Input that can't be converted (§2.5) is marked with the reason and disables Merge.

## 5. Phases

Each phase ends with `mise run ci` passing and something that can be checked.

### Phase 0: Scaffold (built)

1. Set up the repository. Git-ignore `target/` and `sources/` (a nested clone), and record the upstream URL and
   commit in the README.
2. Copy and adapt the files in §3.1, except the settings store and file dialogs (Phase 3) and the
   release workflow (Phase 6), which nothing uses yet. Add `LICENSE` (GPL-3.0) and a README with credits.
3. Show an empty window with the two tabs. Set up logging and the fatal error box.
4. Add the Windows CI workflow.

**Done when:** `xlive-rust.exe` opens the window, and `fmt`, `clippy` and `test` pass locally. CI is
checked when the branch is pushed to `carl-eis/x-live-rust`.

### Phase 1: Format library (built)

1. `session.rs`: session ID to and from date and time; `SE_LOG.BIN` read and write; folder scan that
   accepts an `X_LIVE` folder or a single session and lists damaged sessions with the reason.
2. `wav`: a chunk reader that skips unknown chunks, honours odd-size padding and checks sizes against
   the file; the X-Live take header; a WAV writer with cue points. The writer reserves space for
   `ds64` so a file can become RF64 when it is finished.
3. `sample.rs`: conversions between the X-Live word and 8/16/24/32-bit integer and 32-bit float.
4. A test helper that generates small sessions with any channel count, take count, markers and name.

**Done when:**
- Unit tests cover the layouts in §2, including a truncated `SE_LOG.BIN` and bad sizes.
- The RF64 switch is tested with a lowered size limit, not a 4 GB file.
- An ignored test that reads the folder in `XLIVE_TEST_DATA` parses all 9 example sessions, and
  re-encoding each `SE_LOG.BIN` gives identical bytes. The take header we would write matches each
  real one, apart from the filler in the JUNK area.

### Phase 2: Split engine (built)

1. The split job: several sessions, channel selection, stereo pairs, bit depths, takes joined.
2. Skip silent: track each output's peak while writing, then delete silent outputs at the end. This
   reads the SD card only once.
3. Marker export: cue points and `markers.txt`.
4. Safe file names: illegal characters, reserved names such as `CON`, and duplicates.
5. Checks before starting: free disk space, and output not inside a source session.
6. Progress, cancel and clean-up.

**Done when:**
- Generated sessions with 1 and 3 takes, at 8, 16 and 32 channels, split to the expected samples.
- Cancelling leaves no `.part` files.
- On one example session, the 24-bit samples match those from the C tool, or from an independent
  script if the C tool can't be built.

### Phase 3: Split tab (built, DAW check open)

1. Session list, channel table, options, folder pickers, progress and summary.
2. Settings and presets in `%APPDATA%\XLiveRust\config.json`; restore the last setup at start.
3. Rename: validate (16 ASCII characters), confirm, then write only the 16 name bytes and read them
   back. Explain the failure if the card is write-protected.

**Done when:** all 9 example sessions split in one run from the GUI, the window stays responsive, the
files open in a DAW, and presets survive a restart. Test Rename on a copy, never on the originals.

This is the first useful build. Tag it `v0.1.0` if you want an early release; that means doing the
release workflow from Phase 6 now.

### Phase 4: Scene names (built, real scene file open)

1. Parse `/ch/NN/config "name" icon colour source` lines, including empty and unquoted names.
2. Map names as the C tool does: recorded channel *n* takes the name of the first console channel
   whose source is *n*, or else the name of console channel *n*. Empty names become `Ch 01`.
3. Fill the channel table, which stays editable, so the user can correct a wrong mapping.

The source number only matches the recorded channel if the card's routing is the plain 1-32 layout.
Say so in the UI.

**Done when:** tests pass on hand-written lines based on the upstream README, and on a real `.scn`
file exported from your console (see §7).

### Phase 5: Merge (built, console test open)

1. Input inspection, channel assignment, and validation against the strict rules (§2.5).
2. The merge job: convert, pad, interleave, divide into takes, write `SE_LOG.BIN` last. Build in a
   temporary folder and rename it at the end. If the session ID is taken, add 2 seconds.
   Run the self-check (§2.5) before the rename.
3. Markers from text or a file, separated by commas, spaces or new lines. At most 100, sorted;
   reject any past the end of the session.
4. **First console test:** put a small merged session on a card and play it on the X32. Do this before
   building the tab.
5. The Merge tab.

**Done when:**
- The X32 loads and plays a small merged session from the card. Until then, Phase 5 is not done.
- Each row of §2.5 has a test: input is converted as described or refused, and the self-check rejects a
  deliberately damaged session.
- For the same input, the output matches that of `X32Wav_Xlive.c` byte for byte, apart from the
  differences listed in §2.5. If the C tool can't be built, compare with a fixture worked out from its
  source, and say so in the progress notes.
- Splitting a session and merging the result gives the same samples, apart from padding.
- Take division is tested with a lowered take size.
- Markers survive a round trip through `markers.txt`, to within one sample.

### Phase 6: Console checks and release (v0.1.0 released, console checks open)

1. Check on the console, with a spare SD card:
   - a merged 8, 16 and 32 channel session loads and plays, with the right channels;
   - its name and markers appear;
   - a merged session of more than one take (over 4 GB) plays across the join;
   - a session renamed by the app still loads;
   - the session's date and time display correctly.
2. Record on the console a session with a name and markers, and one over 4 GB if practical. Add them
   to the test folder and repeat the Phase 1 to 3 checks.
3. Open an RF64 output (over 4 GB) in your DAW.
4. Write the README: usage, screenshots, limits, licence and credits.
5. Release workflow: on a `v*` tag, check it matches `Cargo.toml`, build, and attach
   `xlive-rust.exe`. The exe is unsigned, so the README explains the SmartScreen warning.

**Done when:** the console checks are recorded in `docs/`, and the released exe runs on a PC without
Rust or the Visual C++ redistributable.

### Phase 7: Playback (built, listening check open)

1. `playback.rs` in the core: read a session from any frame across takes, mix the chosen channels
   to stereo, and change the sample rate to the sound output's.
2. The player bar on the Split tab: **Play** on each session row, play/pause, stop, ±10 s, a seek
   bar, the time, **Listen** (ticked channels, or one channel or pair) and volume.
3. A reader thread keeps a short queue filled; the sound card's callback never reads files.

**Done when:** the core is tested on generated sessions with several takes and both sample rates,
and a console recording plays, seeks and stops in the release build. Listen to one by ear.

### Phase 8: Workflow (built, REAPER check open)

1. Levels in the channel table: a quick scan in the core, raised by playback; silent rows marked.
2. Solo on each channel row, and keyboard shortcuts.
3. Dimmed rows past the ticked sessions, a smaller player bar, and the Merge tab polish.
4. A REAPER project per split session, and TPDF dither for 16 and 8 bits.

**Done when:** the core parts are tested, the release build is driven through the new controls on a
console recording, and a split's project opens in REAPER with its tracks and markers.

### Phase 9: Waveforms (built, SD card check open)

The plan is `05-waveform-seek-bar.md`.

1. `overview.rs` in the core: a few short pieces of each of 2048 columns, read coarse to fine, and
   the masks drawn from them. It replaces the level scan.
2. The seek bar: a waveform of all channels, the played part, markers, hover time, click and drag,
   keys, and the slider's accessibility.
3. A waveform in each channel row, which seeks while a session plays, hidden when the table is
   narrow.

**Done when:** the core is tested, the release build is driven through the seek bar and the rows on
the example recordings, and the waveforms of the largest one are complete within a few seconds from
an SD card.

### Phase 10: New design (built, screen reader check open)

The design is `designs/X-Live Rust — friendlier UI.pdf`.

1. The theme and the app's own controls, the header, and the Help menu.
2. The Split tab as three steps, the player bar, and the texts the steps need from Rust (days,
   quick names, silent channels, what the split makes).
3. The Merge tab as three steps, with dragging to reorder.

**Done when:** everything the old layout could do still works in the release build, driven on the
example recordings, and the screenshots match the design.

## 6. Risks

| Risk | Response |
|---|---|
| The console rejects merged sessions | Test a small merged session on the console as soon as Phase 5 writes one, before building the tab. If it fails, compare it byte by byte with a console recording and with the C tool's output for the same input. Do not release merge until the console accepts it. |
| Real multi-take sessions differ from the C code's description | Get a real one early if you can. Until then, multi-take support is verified only on generated data. |
| "Skip silent" drops a channel that mattered | Adjustable threshold; the summary names every skipped channel and its peak; the source is untouched. |
| A wrong write damages a recording | Only Rename writes to a source; it changes 16 bytes and asks first. |
| 32 outputs at once are slow on hard disks | Large per-file buffers; measure in Phase 2 with the 904 MB session. |
| Outputs over 4 GB on a FAT32 drive fail | Report the limit clearly and suggest exFAT or NTFS. |

## 7. Needed from you

| What | Needed by | State |
|---|---|---|
| A `.scn` file exported from the console | Phase 4 | Still needed |
| A spare SD card and time at the console | Phase 5 (first load test), Phase 6 | Still needed; the checks are in `02-console-checks.md` |
| A session with a name and markers, ideally also one over 4 GB | As early as possible; Phase 6 at the latest | Still needed |
| Which DAW you use, to check cue points and RF64 | Phase 3 | Still needed |
