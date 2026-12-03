# X-Live Rust

A Windows app for multitrack recordings made by the X-Live SD card expansion of the Behringer X32
and Midas M32.

- **Split** X-Live sessions into one WAV per channel or stereo pair.
- **Merge** separate WAVs into a session the X-Live card can play.

## Status

Early development: the app opens a window with empty Split and Merge tabs. **Splitting and merging
don't work yet.** The library that reads and writes the X-Live format is in place, but the window
doesn't use it. The [implementation plan](docs/01-plan.md) has the design, the X-Live file format
and the phases.

| Phase | Content | State |
|---|---|---|
| 0 | Project scaffold | Built |
| 1 | X-Live and WAV format library | Built |
| 2 | Split engine | Not started |
| 3 | Split tab, presets, session renaming | Not started |
| 4 | Channel names from scene files | Not started |
| 5 | Merge | Not started |
| 6 | Console checks and release | Not started |

## Planned features

**Split**

- List every session in an `X_LIVE` folder and split several in one run
- Choose and name channels, or read the names from an X32 scene file
- Save channel setups as presets
- Stereo pairs, 8/16/24/32-bit output, and skipping silent channels
- Export session markers as WAV cue points and a text file
- RF64 for files over 4 GB

**Merge**

- Use WAVs with any file names: 16, 24 or 32-bit, mono or stereo
- Pad short files with silence
- Add a session name and markers

An existing session can also be renamed.

## Building from source

You need Windows, [Rust](https://rustup.rs) and the Visual Studio C++ build tools. rustup installs
the toolchain named in `rust-toolchain.toml`.

```powershell
cargo run                # debug build, also logs to the console
cargo build --release    # target\release\xlive-rust.exe
```

With [mise](https://mise.jdx.dev), `mise run ci` runs the same checks as CI.

One test is skipped by default because it needs console recordings. It only reads them:

```powershell
$env:XLIVE_TEST_DATA = 'D:\path\to\X_LIVE'
cargo test -p xlive-core -- --ignored
```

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
