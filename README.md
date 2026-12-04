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
| 6 | Console checks and release | Released (latest v0.6.1); console checks to do |
| 7 | Playback on the Split tab | Built; in v0.2.0 |
| 8 | Workflow: levels, solo, shortcuts, dither, REAPER projects | Built; in v0.3.0 |
| 9 | Waveform seek bar and a waveform in each channel row | Built; in v0.4.0 |
| 10 | New design: three steps, a dark theme with an amber accent | Built; in v0.5.0 |

## Download

`xlive-rust.exe` is attached to each release on the
[releases page](https://github.com/carl-eis/x-live-rust/releases). It is one portable file for
64-bit Windows 10 and 11: there is nothing to install, and it needs no other software. Put it
anywhere and run it.

The exe isn't signed, so Windows SmartScreen may say "Windows protected your PC" the first time. Click
**More info**, then **Run anyway**. If you'd rather not, build it yourself (below).

## Splitting

**Change folder** (Ctrl+O) at the top chooses the `X_LIVE` folder of the SD card (or a copy of it),
or a single recording. Then the tab has three steps, side by side:

1. **Pick recordings**: click a recording to open its channels in step 2, and tick the recordings to
   split. They are grouped by day, with the time, length and channel count of each; ones without a
   name on the console say **Untitled recording**.
2. **Name your channels** of the open recording: type a name for each channel, or click a **Quick
   name** (Vocal, Keys, Kick, ...) to fill the highlighted channel and move on to the next. The
   chain next to an odd channel's number links it with the next channel as one stereo file; the
   next row then says **Right side of 03**, and another click on the chain splits them again.
   **Save as preset** keeps the channel setup, to use on other recordings.
3. **Export**: choose the folder to save to, the file quality (8, 16, 24 or 32-bit) and the options,
   then press **Split** (Ctrl+Enter). **You'll get** says how many folders and files the split
   makes.

Each recording has its own channel setup: which channels to split, their names and the stereo
pairs. A recording starts with every channel ticked and no names, and is split with its own setup.
The setups are kept in the settings, by the recording's folder, so they are still there when the app
starts again, also if the card is read from another drive.

The channel table shows a waveform and the peak level of each channel of the open recording; the
line under the step's title says which one it is. Seeing which
channel holds the kick, the talking or nothing makes naming them quicker. Each row's waveform is
scaled to its own loudest moment (raised by at most 30 dB, so a channel with nothing on it stays a
flat line); the level beside it gives the real level. When the table is too narrow, the rows hide
their waveforms.

A quick scan reads a few short pieces of the recording spread over its length, never the whole of a
long one: from a disk it takes well under a second. The outline shows at once and then sharpens.
Playing a recording raises the levels to what was heard, so the real peak can be higher than shown;
the note under the table says so. With **Skip silent channels** on, channels below the threshold
leave the table for a box that lists them, **N silent channels will be skipped**, and the split
leaves them out; **Show them** brings them back into the table. Channels the recording doesn't
have are hidden, and the split ignores them.

Each session gets its own new folder, named by date, time and session name. Existing files are never
overwritten. Cancelling keeps the sessions that are finished and removes the unfinished one.

- Output is 8, 16, 24 (default) or 32-bit WAV, and RF64 for files over 4 GB. **Dither** (on by
  default) adds TPDF dither when writing 16 or 8 bits.
- Channels with a peak below the silence threshold are left out. The summary lists them.
- Markers become cue points in each WAV, and `markers.txt` with the times in seconds.
- **REAPER project** also writes a `.RPP` file into each session's folder: one track per file,
  named like the file, and the markers. Open it in REAPER to start mixing. It refers to the files
  by name, so the folder can be moved as a whole.

**Names from scene file** fills the channel names from an X32 scene file (`.scn`, saved on the console
or with X32-Edit). Each recorded channel gets the name of the console channel whose source is the
input with its number, or else of the console channel with its number. That is only right if the
card records local inputs 1 to 32 in order, which is the console's default routing; check the names,
which you can still edit.

The pencil next to a recording renames it (at most 16 characters) in its `SE_LOG.BIN`. It is the
only function that writes to the recordings, and it asks first.

## Listening

The round play button next to a recording opens it in step 2, loads it into the player bar at the
bottom of the window and starts playing it through the default Windows sound output; on the
recording that is loaded it pauses and plays. Opening another recording to name its channels doesn't
stop the one playing. The bar has play and pause, back and forward 10 s, stop (which goes back to
the start), the recording's name and date, **Listen to**, a volume slider, a close button, and a
seek bar that is a waveform of the whole recording:

- It shows all channels together, whatever is soloed, with the part already played in amber and the
  recording's markers as blue lines.
- Click anywhere to jump there, or drag: the audio follows when you let go. A click near a marker
  lands exactly on it.
- Hovering shows the time under the pointer.
- After a click (or Tab), **Left** and **Right** move 5 s, and **Home** and **End** go to the start
  and the end.

While step 2 shows the recording that is playing, the waveforms in the channel rows show the played
part too, and a click on one also jumps there, without changing the solo. On another recording, a
click on a channel's waveform loads that recording and plays it from there.

While step 2 shows the loaded recording, each channel row has a solo button (headphones): it plays only that
channel (or pair), and clicking it again goes back to the ticked channels. **Up** and **Down** move
the solo to the next channel, so you can click down the table and name the channels as you hear
them. **Listen to** offers the same choice as a list: the channels ticked in the channel table (the default),
or a single channel or stereo pair. Single channels play in the middle and stereo pairs left and
right; ticking channels or changing the pairs is heard at once. Playback only reads the recording.

Until a recording is loaded, the player bar is one line, so the steps get the room.

## Merging

![The Merge tab](docs/images/merge.png)

1. **Add WAV files** (**Add files**, Ctrl+O): WAV files with any names, 16, 24 or 32-bit (also
   32-bit float), mono or stereo, at 44.1 or 48 kHz. Files added together are sorted by name.
   Channels follow the list order, and a stereo file fills two channels. Drag a file by its handle,
   or use its arrows, to move it; the cross removes it.
2. **Session details**, both optional: the name on the console (at most 16 characters), and markers:
   times in seconds, separated by commas, spaces or new lines, typed in or loaded from a file such
   as the `markers.txt` that splitting writes.
3. **Save to the SD card**: choose the `X_LIVE` folder of the card, and press **Merge** (Ctrl+Enter).

The app converts what it must to the format the console records: 24-bit samples, 8, 16 or 32
channels (unused ones are silent), all files padded with silence to the longest, and takes of at
most 4 GB. The list says what will happen to each file, and the line under it what the session will
be. What can't be converted is refused with the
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
fields. The **Keyboard shortcuts** button lists them too.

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
`%LOCALAPPDATA%\XLiveRust\logs` (**Help**, then **Open logs folder**); set `XLIVE_LOG=debug` for more
detail.

## Building from source

You need Windows, [Rust](https://rustup.rs) and the Visual Studio C++ build tools. rustup installs
the toolchain named in `rust-toolchain.toml`.

### Quick start

Run these in PowerShell from the repository's folder:

1. Build and start the app (debug build, also logs to the console):

   ```powershell
   cargo run
   ```

2. Run the tests:

   ```powershell
   cargo test --workspace --locked
   ```

3. Check formatting and lints, as CI does:

   ```powershell
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   ```

4. Build the release exe (`target\release\xlive-rust.exe`):

   ```powershell
   cargo build --workspace --release --locked
   ```

`cargo fmt --all` fixes the formatting. With [mise](https://mise.jdx.dev) the same commands are
tasks: `mise run test` (step 2), `mise run lint` (step 3), `mise run fmt` (fixes the formatting),
and `mise run ci` (steps 2 to 4, the same checks as CI).

### Releases and console tests

Pushing a tag such as `v0.1.0` that matches the version in `Cargo.toml` builds the exe and attaches it to a GitHub release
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
