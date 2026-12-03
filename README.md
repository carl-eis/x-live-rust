# X-Live Rust

A Windows app for multitrack recordings made by the X-Live SD card expansion of the Behringer X32
and Midas M32.

- **Split** X-Live sessions into one WAV per channel or stereo pair.
- **Merge** separate WAVs into a session the X-Live card can play.

## Status

Early development: **splitting works, merging doesn't yet.** Splitting was tested on 16-channel
console recordings of one take. Other channel counts, longer recordings (several takes) and markers
were only tested on generated sessions. The [implementation plan](docs/01-plan.md) has the design, the
X-Live file format, the phases, and what has and hasn't been checked.

| Phase | Content | State |
|---|---|---|
| 0 | Project scaffold | Built |
| 1 | X-Live and WAV format library | Built |
| 2 | Split engine | Built |
| 3 | Split tab, presets, session renaming | Built |
| 4 | Channel names from scene files | Not started |
| 5 | Merge | Not started |
| 6 | Console checks and release | Not started |

## Splitting

1. Choose the `X_LIVE` folder of the SD card (or a copy of it), or a single session, and tick the
   sessions.
2. Choose and name the channels. "Stereo with next" makes one stereo file of two channels. **Save as**
   keeps the channel setup as a preset.
3. Choose the output folder and options, then press **Split**.

Each session gets its own new folder, named by date, time and session name. Existing files are never
overwritten. Cancelling keeps the sessions that are finished and removes the unfinished one.

- Output is 8, 16, 24 (default) or 32-bit WAV, and RF64 for files over 4 GB.
- Channels with a peak below the silence threshold are left out. The summary lists them.
- Markers become cue points in each WAV, and `markers.txt` with the times in seconds.

**Rename** changes a session's name (at most 16 characters) in its `SE_LOG.BIN`. It is the only
function that writes to the recordings, and it asks first.

## Planned features

Channel names from an X32 scene file, and:

**Merge**

- Use WAVs with any file names: 16, 24 or 32-bit, mono or stereo
- Pad short files with silence
- Add a session name and markers

## Building from source

You need Windows, [Rust](https://rustup.rs) and the Visual Studio C++ build tools. rustup installs
the toolchain named in `rust-toolchain.toml`.

```powershell
cargo run                # debug build, also logs to the console
cargo build --release    # target\release\xlive-rust.exe
```

With [mise](https://mise.jdx.dev), `mise run ci` runs the same checks as CI.

Two tests are skipped by default because they need console recordings. They only read them; the second
one also needs a folder for its output in `XLIVE_TEST_OUTPUT`:

```powershell
$env:XLIVE_TEST_DATA = 'D:\path\to\X_LIVE'
$env:XLIVE_TEST_OUTPUT = 'E:\path\to\empty-folder'
cargo test --release -p xlive-core -- --ignored
```

Settings and presets are in `%APPDATA%\XLiveRust\config.json`.

Logs are in `%LOCALAPPDATA%\XLiveRust\logs` (**Help > Open logs folder**). Set `XLIVE_LOG=debug` for
more detail.

| Folder | Content |
|---|---|
| `crates/xlive-core` | Everything except the window |
| `crates/xlive-app` | The window (Slint) and the `xlive-rust` program |
| `docs` | The plan |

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

[GPL-3.0-or-later](LICENSE), like the C programs it is based on. Thanks to Patrick-Gilles Maillot for working
out and publishing the X-Live format. The interface uses [Slint](https://slint.dev) under its GPLv3
option.

Behringer, Midas, X32, M32 and X-Live are trademarks of their owner. This project is not affiliated
with or endorsed by them.
