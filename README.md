# X-Live Rust

A Windows app for multitrack recordings made by the X-Live SD card expansion of the Behringer X32
and Midas M32.

- **Split** X-Live sessions into one WAV per channel or stereo pair, with channel names typed in,
  kept as presets, or taken from an X32 scene file.
- **Merge** separate WAVs into a session the X-Live card can play.
- **Listen** to a session before splitting it, with a waveform seek bar, and solo one channel at a
  time.
- **See each channel**: a waveform and the level of each one before splitting, and which ones "skip
  silent" will leave out.

![The Split tab](docs/images/split.png)

## Status

Early development. **Splitting works. Merging works, but merged sessions haven't been played on a
console yet**, so try one on your X32 before you rely on it.

Splitting was tested on 16-channel console recordings of one take. Merging writes exactly what the
original `X32Wav_Xlive` tool writes for the same input, and a console recording that is split and
merged again comes back with the same audio. Other channel counts, longer recordings (several takes),
markers and scene files were only tested on generated files. The [implementation plan](docs/01-plan.md)
has the design, the X-Live file format, and what has and hasn't been checked; the
[console checks](docs/02-console-checks.md) list what still needs a console.

| Phase | Content | State |
|---|---|---|
| 0 | Project scaffold | Built |
| 1 | X-Live and WAV format library | Built |
| 2 | Split engine | Built |
| 3 | Split tab, presets, session renaming | Built |
| 4 | Channel names from scene files | Built; not yet tried with a scene from a console |
| 5 | Merge | Built; not yet tried on a console |
| 6 | Console checks and release | Released (latest v0.3.0); console checks to do |
| 7 | Playback on the Split tab | Built; in v0.2.0 |
| 8 | Workflow: levels, solo, shortcuts, dither, REAPER projects | Built; in v0.3.0 |
| 9 | Waveform seek bar and a waveform in each channel row | Built; not released yet |

## Download

`xlive-rust.exe` is attached to each release on the
[releases page](https://github.com/carl-eis/x-live-rust/releases). It is one portable file for
64-bit Windows 10 and 11: there is nothing to install, and it needs no other software. Put it
anywhere and run it.

The exe isn't signed, so Windows SmartScreen may say "Windows protected your PC" the first time. Click
**More info**, then **Run anyway**. If you'd rather not, build it yourself (below).

## Splitting

1. Choose the `X_LIVE` folder of the SD card (or a copy of it), or a single session, and tick the
   sessions.
2. Choose and name the channels. **Stereo** makes one stereo file of the channel and the next one.
   **Save as** keeps the channel setup as a preset, and the last setup comes back when the app
   starts.
3. Choose the output folder and options, then press **Split** (Ctrl+Enter).

The channel table shows a waveform and the peak level of each channel of one session: the one in
the player, or else the first ticked one. The line under the table says which. Seeing which channel
holds the kick, the talking or nothing makes naming them quicker. Each row's waveform is scaled to
its own loudest moment (raised by at most 30 dB, so a channel with nothing on it stays a flat line);
the level beside it gives the real level. When the table is too narrow, the rows hide their
waveforms.

A quick scan reads a few short pieces of the session spread over its length, never the whole of a
long one: from a disk it takes well under a second. The outline shows at once and then sharpens.
Playing a session raises the levels to what was heard, so the real peak can be higher than shown;
the line under the table says which. Channels below the silence threshold are marked **silent**: with "skip silent" on, the split
leaves them out. Rows that none of the ticked sessions has are dimmed, and the split ignores them.

Each session gets its own new folder, named by date, time and session name. Existing files are never
overwritten. Cancelling keeps the sessions that are finished and removes the unfinished one.

- Output is 8, 16, 24 (default) or 32-bit WAV, and RF64 for files over 4 GB. **Dither** (on by
  default) adds TPDF dither when writing 16 or 8 bits.
- Channels with a peak below the silence threshold are left out. The summary lists them.
- Markers become cue points in each WAV, and `markers.txt` with the times in seconds.
- **REAPER project** also writes a `.RPP` file into each session's folder: one track per file,
  named like the file, and the markers. Open it in REAPER to start mixing. It refers to the files
  by name, so the folder can be moved as a whole.

**Names from scene...** fills the channel names from an X32 scene file (`.scn`, saved on the console
or with X32-Edit). Each recorded channel gets the name of the console channel whose source is the
input with its number, or else of the console channel with its number. That is only right if the
card records local inputs 1 to 32 in order, which is the console's default routing; check the names,
which you can still edit.

**Rename** changes a session's name (at most 16 characters) in its `SE_LOG.BIN`. It is the only
function that writes to the recordings, and it asks first.

## Listening

**Play** next to a session loads it into the player bar under the lists and starts playing it
through the default Windows sound output. The bar has **Play**/**Pause**, **Stop**, **-10 s** and
**+10 s**, **Close**, a volume slider, and a seek bar that is a waveform of the whole session:

- It shows all channels together, whatever is soloed, with the part already played in blue and the
  session's markers as amber lines.
- Click anywhere to jump there, or drag: the audio follows when you let go. A click near a marker
  lands exactly on it.
- Hovering shows the time under the pointer.
- After a click (or Tab), **Left** and **Right** move 5 s, and **Home** and **End** go to the start
  and the end.

While a session plays, the waveforms in the channel rows show the played part too, and a click on
one also jumps there, without changing the solo.

While a session is loaded, each channel row has a solo button, **S**: it plays only that channel
(or pair), and clicking it again goes back to the ticked channels. **Up** and **Down** move the solo
to the next channel, so you can click down the table and name the channels as you hear them.
**Listen** offers the same choice as a list: the channels ticked in the channel table (the default),
or a single channel or stereo pair. Single channels play in the middle and stereo pairs left and
right; ticking channels or changing the pairs is heard at once. Playback only reads the recording.

Until a session is loaded, the player bar is one line, so the lists get the room.

## Merging

![The Merge tab](docs/images/merge.png)

1. **Add files...** (Ctrl+O): WAV files with any names, 16, 24 or 32-bit (also 32-bit float), mono or
   stereo, at 44.1 or 48 kHz. Files added together are sorted by name. Channels follow the list
   order, and a stereo file fills two channels; use **Up** and **Down** to change it.
2. Optionally give the session a name (at most 16 characters) and markers: times in seconds,
   separated by commas, spaces or new lines, typed in or loaded from a file such as the
   `markers.txt` that splitting writes.
3. Choose the `X_LIVE` folder of the SD card as the output, and press **Merge** (Ctrl+Enter).

The app converts what it must to the format the console records: 24-bit samples, 8, 16 or 32
channels (unused ones are silent), all files padded with silence to the longest, and takes of at
most 4 GB. The list says what will happen to each file. What can't be converted is refused with the
reason: different sample rates, more than 32 channels, 8-bit audio, or files with more than two
channels.

The session is named by the time it was made, as the console names its recordings. It is built in a
temporary folder, read back and checked, and only then gets its real name, so a card never holds a
half-written session.

## Keyboard shortcuts

| Key | Does |
|---|---|
| Space | Play or pause |
| Up, Down | Solo the channel above or below |
| Left, Right, Home, End | Move 5 s, or go to the start or end, when the seek bar has the focus |
| Ctrl+O | Choose the source (Split), or add files (Merge) |
| F5 | Read the source again |
| Ctrl+Enter | Split, or merge |
| Esc | Close a dialog |

Keys go to a text field first while you type in it, so Space, Up and Down only work outside text
fields. **Help > About** lists them too.

## Limits

- Windows only, and no command line.
- No resampling: merged files must all be 44.1 kHz or all 48 kHz.
- A recording that continues on a second card can't be joined.
- Projects only for REAPER, not for other DAWs. Playback is for checking recordings: it uses the
  default sound output, and changes the sample rate in a simple way if the output's differs from the
  session's.
- Files can't be dropped onto the window: Slint 1.18 doesn't support it on Windows yet.
- Files over 4 GB need a drive formatted as exFAT or NTFS, not FAT32. The X-Live card itself never
  gets files over 4 GB.

## Settings and logs

Settings and presets are in `%APPDATA%\XLiveRust\config.json`. Logs are in
`%LOCALAPPDATA%\XLiveRust\logs` (**Help > Open logs folder**); set `XLIVE_LOG=debug` for more
detail.

## Building from source

You need Windows, [Rust](https://rustup.rs) and the Visual Studio C++ build tools. rustup installs
the toolchain named in `rust-toolchain.toml`.

```powershell
cargo run                # debug build, also logs to the console
cargo build --release    # target\release\xlive-rust.exe
```

With [mise](https://mise.jdx.dev), `mise run ci` runs the same checks as CI. Pushing a tag such as
`v0.1.0` that matches the version in `Cargo.toml` builds the exe and attaches it to a GitHub release
(`.github/workflows/release.yml`).

Some tests are skipped by default because they need console recordings or the C tools' output. They
only read those files; the split test also needs an empty folder for its output in
`XLIVE_TEST_OUTPUT`. `console_recordings_overview` compares the waveform scan with every sample of
each recording (add `--nocapture` to see the numbers):

```powershell
$env:XLIVE_TEST_DATA = 'D:\path\to\X_LIVE'
$env:XLIVE_TEST_OUTPUT = 'E:\path\to\empty-folder'
cargo test --release -p xlive-core console_recordings -- --ignored
```

| Folder | Content |
|---|---|
| `crates/xlive-core` | Everything except the window |
| `crates/xlive-app` | The window (Slint) and the `xlive-rust` program |
| `docs` | The plan, the console checks, and the screenshots |

## Reference sources

This project re-implements two C programs by Patrick-Gilles Maillot, `X32Xlive_Wav.c` and
`X32Wav_Xlive.c`, from [pmaillot/X32-Behringer](https://github.com/pmaillot/X32-Behringer). They
aren't needed to build the app and aren't part of this repository. To read along, clone them into
the git-ignored `sources` folder, at the commit the plan is based on:

```powershell
git clone https://github.com/pmaillot/X32-Behringer.git sources/X32-Behringer
git -C sources/X32-Behringer checkout 73870aa103bde6d7f5fe6898e837188b1107b3ea
```

## Licence and credits

[GPL-3.0-or-later](LICENSE), like the C programs it is based on. Thanks to Patrick-Gilles Maillot for
working out and publishing the X-Live format. The interface uses [Slint](https://slint.dev) under
its GPLv3 option.

Behringer, Midas, X32, M32 and X-Live are trademarks of their owner. This project is not affiliated
with or endorsed by them.
