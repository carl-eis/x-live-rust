# 03: Improvement suggestions

A review of v0.2.0 (branch `feat/improvement-suggestions`, 2026-12-04): the code, the docs, and the
release build run on the 9 example recordings. The security review for making the repository public
is in `04-security-review.md`.

## 1. Summary

The app is in good shape. The core library is careful: every size in `SE_LOG.BIN` and the WAV
headers is checked before use, unfinished output is always cleaned up, the source is never written
except by Rename, and the 73 unit tests pass. Splitting, playback and the merge list all worked in
the release build.

The suggestions below are mostly about the workflow and the window, not about correctness. The most
useful ones:

1. **Do console check 1** (`02-console-checks.md`). Merge is still untested on an X32. Do it
   before the repository becomes public and people start using merge.
2. **Split, then merge, moves channels** when "skip silent" left a channel out (§3.1).
3. **Every split warns about channels 17-32** with the default setup (§3.2).
4. **Levels in the channel table** and **solo/mute while playing**, so that naming channels
   needs less guessing (§4.1, §4.2).
5. **The settings file is overwritten on exit even if it couldn't be read** (§3.3).

Each suggestion has a rough size: **S** (an hour or two), **M** (a day), **L** (several days).

**Status (2026-12-04):** §4.1 to §4.8 are built on `feat/workflow-improvements` (Phase 8 in
`01-plan.md`). §4.6's drag and drop isn't possible with Slint 1.18, and §4.9 waits for a real
example. Sections 3 and 5 are still open.

## 2. How this was checked

- `cargo test --workspace`: 77 passed, 3 ignored (they need console recordings or C tool output).
- The release build, driven through Windows UI Automation, with `config.json` backed up first and
  restored after:
  - The Split tab loaded all 9 sessions from `X_LIVE`.
  - **Play** on `5D174B85` (3:50) played; **+10 s**, **Stop** and the **Listen** list worked. The
    log shows the 48 kHz stereo output was used.
  - One session (`5D094CD5`) was split to a scratch folder. The result had 6 files and 10 channels
    skipped as silent, and the summary is shown below.
  - The Merge tab loaded the 6 files that an earlier split wrote in `WhatAGod\...`, through the
    file dialog.
  - The window was checked at 640×480, at its declared minimum (800×560), and at 1600×1000.
- The plan, the console checks and the README were read against the code.

The split summary from that run:

```
Finished 1 of 1 sessions in 00:00.
2026-08-09 09:38:42
  Folder: ...\out\2026-08-09 09-38-42
  Files (6): 01.wav, 02.wav, 03.wav, 04.wav, 06.wav, 07.wav
  Skipped as silent: 05 (peak -91.6 dBFS), 08 (peak -98.3 dBFS), ...
  Note: the session has 16 channels, so these were ignored: 17-32
```

## 3. Problems found

### 3.1 Split, then merge, moves channels (M)

With "skip silent" on, the split leaves out silent channels, so the folder holds `01.wav` to
`04.wav`, then `06.wav`. Merge places the files in list order, so `06.wav` becomes channel 5,
`07.wav` channel 6, and so on. Seen in the GUI: the Merge list showed `06.wav` on Ch 5. On the
console this puts the audio on the wrong fader. Unless the user notices, it fails silently.

Suggestions, best first:
- When every file name starts with the numbers the split writes (`05_`, `05-06_`, or `05.wav`),
  offer to **place each file on its own channel**. Missing channels stay silent. The plan already
  pads with silent channels up to 8, 16 or 32, so gaps inside the session are the same idea.
- Or give each row an editable start channel, and an **Add silence** row for gaps.
- At the least, warn when numbered names skip a number ("05 is missing; 06.wav will be channel 5").

Related: add **Add folder...**. It adds every WAV in a folder and loads `markers.txt` if there is
one. This turns "merge back what I split" into one step (S, once the above exists).

### 3.2 Every split warns about channels 17-32 (S)

The default channel setup ticks all 32 rows. So every 16-channel session reports "the session has 16
channels, so these were ignored: 17-32", although the user chose nothing. A warning that always
appears trains people to skip the summary, where the real warnings are.

Suggestion: warn only about rows past the session that the user changed: named, paired, or ticked
after being unticked. Or warn only when *no* ticked session has those channels. Also grey out
channel rows past the largest ticked session (§4.4).

### 3.3 Settings are overwritten after a failed load (S)

`ConfigStore::load_or_default` copies an unusable file to `config.json.bad` and returns the defaults.
`ui/app.rs:106` then saves on exit, so `config.json` becomes the defaults. That is fine for a broken
file. For `NewerVersion` (a file from a newer build), an older build will silently drop the user's
presets on the next exit. The `.bad` copy exists, but nobody will know to look for it.

Suggestion: after `NewerVersion`, don't save at all (or save to a different file), and say so in
the start-up message. Tell the user where the `.bad` file is in the message for a damaged file too.

### 3.4 Session names disappear in a narrow window (S)

At the minimum size (800×560) the session row shows `2026-08-09 09:27:34...`: the date fills the
space, and the name ("King of Kings") is cut off. The name is what users recognise. Suggestion: put
the name first, or on its own line, and shorten the date (`09 Aug 09:27`). Also add a tooltip with
the whole line.

### 3.5 The README screenshot is out of date (S)

`docs/images/split.png` was taken before Phase 7, so it has no **Play** buttons and no player bar.
It is the first thing a visitor sees on GitHub. Take it again from generated demo sessions (mapped to a
drive letter with `subst X:` so no personal path shows), and consider a short GIF of the split-and-play flow.

### 3.6 The menu bar is not visible to UI Automation (S to check)

**File** and **Help** don't appear in the UI Automation tree. Every other control does, with good
`accessible-label`s. This means screen readers can't reach **Quit**, **About** or **Open logs
folder**. It's probably Slint's `MenuBar`. Check the Slint issue tracker, and if it can't be fixed,
make the same commands reachable another way (for example, keyboard shortcuts listed in About).

## 4. Workflow improvements

Built in Phase 8, except §4.9 and dropping files (§4.6). How each was done is in `01-plan.md`.

### 4.1 Levels in the channel table (M)

Naming channels is the slowest part of splitting, and the user can't see which channels hold
anything. A **peak meter per channel row** would help a lot. It could be filled in by:
- a quick scan of the first ticked session in the background (reading every Nth block is enough for
  a rough peak), or
- the player while it plays (cheap: `Mix::apply` already touches every sample).

Then also mark rows below the silence threshold ("silent, will be skipped"). The user sees before
splitting what "skip silent" will do, instead of reading about it in the summary.

### 4.2 Solo and mute while playing (M)

**Listen** picks one source from a drop-down list, and unnamed channels appear only as `1`, `2`,
`3`... To find the kick drum, the user has to open the list 16 times. Suggestions:
- A small **solo** (headphones) button on each channel row while a session is loaded. Clicking
  another row moves the solo, so the user can click down the table and name channels as they go.
- Keyboard: Up and Down move the solo, Space plays or pauses.
- Keep "Ticked channels" as the no-solo state.

Together with §4.1 this turns the channel table into the main place to work.

### 4.3 Keyboard shortcuts (S)

Space for play/pause, Ctrl+O for the source, F5 for Refresh, Ctrl+Enter for Split or Merge, Esc to
close the summary. List them in About or in tooltips.

### 4.4 Make the channel table fit the sessions (S)

The table always shows 32 rows, even when every ticked session has 16 channels. Grey out the rows
past the largest ticked session, or hide them behind a "show channels 17-32" toggle. This also
helps §3.2.

### 4.5 Hide the player bar until it is used (S)

The player bar takes about 90 px whether a session is loaded or not. At the minimum window size,
that leaves only 4 rows each for sessions and channels. Show a one-line bar ("Press Play next to a
session to listen") until something is loaded, or let the user collapse it.

### 4.6 Merge tab polish (S each)

- "Add the WAV files to merge." is shown in **red**, as if something were wrong. Use the normal
  text colour for next steps and keep red for real problems ("different sample rates").
- Every other row in the file list has dimmer text, so those rows look disabled. Use a background
  stripe and keep the text colour the same.
- The empty list is a large blank area. Put the hint ("Add WAV files; channels follow the list
  order") in the middle of it.
- Dropping files and folders onto the window would be the natural way to add them. Slint's support
  for external file drops is limited on winit; check the current version before planning for it.

### 4.7 REAPER project export (M)

This is listed in Limits as "not done". It is the export with the most value: a `.RPP` with one
track per file, named, with the markers. The user then gets a ready-to-mix project instead of a
folder of WAVs. The format is plain text and well documented. Other DAWs could follow (a Pro Tools
or Logic import is much harder; a generic "AAF" is not worth it).

### 4.8 Dither for 16 and 8-bit output (S)

TPDF dither is a few lines in `sample::encode`. Make it the default when reducing bits, with an
option to switch it off.

### 4.9 Recordings that continue on a second card (L)

In Limits. Long services or gigs will hit it. It needs a real example first (§7 of the plan). Ask
for one together with the console checks.

## 5. Engineering

### 5.1 Fuzz the parsers before going public (S)

`WavInfo::read`, `SeLog::parse`, `scene::parse` and `markers::parse` take untrusted files. The
security review found them careful, but they will now face files from strangers. A `cargo-fuzz`
target for each is small, and a short run in CI (or weekly) keeps it that way. Add property tests
for the round trips that already have examples: SE_LOG encode/parse, markers text, split then merge.

### 5.2 A command line (M)

D3 kept all logic in `xlive-core` for this reason. A small `xlive` CLI (`xlive split <X_LIVE>
--out <dir> --preset "Sunday band"`) makes batch use and scripting possible. It also makes the
ignored console tests easier to run, and could be built for macOS and Linux at almost no cost.

### 5.3 Build on other platforms in CI (S to try)

Nothing in `xlive-core` is Windows-only except some error handling, and Slint, rfd and cpal are
cross-platform. A CI matrix that only *builds and tests* on Ubuntu and macOS costs nothing to try.
X32 users on Macs are common, and once the repository is public, someone will ask. D2 says don't
test elsewhere; building there is a different thing and catches non-portable code early.

### 5.4 Faster splitting from slow cards (M, measure first)

`copy_audio` reads a block, then writes every output, then reads the next block, so reading and
writing never overlap. It also walks every frame once per output. 2.7 GB in 2 seconds from an SSD
shows this isn't a problem there. From an SD card (about 20-90 MB/s) or to a hard disk, a reader
thread with two buffers would overlap the two. Measure on a real card first; the plan lists this as
"not checked".

### 5.5 Smaller items

- **App icon** (S): the window and the exe still use the default icon (Phase 0 note). An icon makes
  the release look finished and helps users find it in the taskbar.
- **Remember the window size and position** (S): it opens at 980×680 every time.
- **Volume** (S): remember the volume; it resets on every start.
- **Docs layout** (S): `01-plan.md` is now part plan and part progress log (§0 is 180 lines).
  Before going public, move §0 into a `CHANGELOG.md` or the release notes, and add a short
  `CONTRIBUTING.md` (how to run `mise run ci`, the ignored tests, and the style of the docs).
- **Release checksums** (S): publish a SHA-256 of `xlive-rust.exe` with each release. The exe is
  unsigned, so this is the only way to check a download (also in `04-security-review.md`).

## 6. Suggested order

| # | Item | Size | Why now |
|---|---|---|---|
| 1 | Console check 1 (`02-console-checks.md`) | - | Merge is advertised but untested; going public makes this matter more |
| 2 | Must-fix items in `04-security-review.md` | S | Before the repository is public |
| 3 | §3.2 the 17-32 warning, §3.3 settings after a failed load | S | Small and clearly wrong |
| 4 | §3.1 channel numbers in merge, with **Add folder...** | M | Prevents a silent mistake |
| 5 | §3.5 screenshot, §5.5 icon and docs layout | S | The first impression on GitHub |
| 6 | §4.1 levels and §4.2 solo | M | The biggest workflow gain |
| 7 | §5.1 fuzzing | S | Cheap protection for a public repository |
| 8 | §4.3 to §4.6, §4.8 polish | S each | Whenever convenient |
| 9 | §4.7 REAPER export, §5.2 CLI, §5.3 other platforms | M | New features, after the above |
