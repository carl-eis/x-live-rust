# 04: Security review

A review of the repository before it is made public on GitHub, and of the code's handling of
untrusted input. As of 2026-12-04, at `5d0b8f0` (v0.2.0) on `feat/improvement-suggestions`.

## Summary

**Verdict: go, after three small decisions.** No secrets, keys, tokens or credentials were found in
the working tree or anywhere in the history (all 22 commits, 8 local branches, 6 remote branches,
tags `v0.1.0` and `v0.2.0`). No audio, recordings or build output were ever committed. The code is
careful with untrusted input: every header size is checked against the file, no output name can
leave the output folder, nothing overwrites an existing file, and there is no `unsafe`, no network
access and no telemetry.

What going public exposes is personal metadata, not secrets: the commit author email, a local folder
path in `docs/01-plan.md`, and the name of another local project. Rewriting the history is the only
way to remove them once pushed; decide before the switch.

### Before going public

1. **Decide about the commit email.** All 22 commits name a personal email address as author (and
   as committer on 17). It becomes public with the repository. Either accept it, or rewrite the
   history to the GitHub noreply address (`git filter-repo --mailmap`) and force-push before going
   public; a rewrite changes every commit ID and the two tags. Either way, set the noreply address
   for future commits (`git config user.email <id>+<login>@users.noreply.github.com`) and turn on
   **Settings > Emails > Block command line pushes that expose my email**.
2. **Remove the local recordings path** from `docs/01-plan.md` lines 28, 46 and 244
   (`D:\Audio Production\...`); use `D:\path\to\X_LIVE` as the README does. It stays in the history
   unless the history is rewritten (it can go in the same `filter-repo` run with
   `--replace-text`). Low impact: a drive letter and folder names, no user name.
3. **Add agent-local files to `.gitignore`**: `.claude/settings.local.json`, `CLAUDE.local.md`. None
   exist now, but one is easily created and committed by accident.

Recommended soon after, not blockers: the CI hardening in R1 to R3 and adding `SECURITY.md` (I3).

## Findings

| # | Severity | Location | Finding | Fix |
|---|---|---|---|---|
| P1 | Medium | git history (author/committer metadata) | Personal email address on every commit | Accept, or rewrite with `git filter-repo --mailmap`; use the noreply address from now on |
| P2 | Low | `docs/01-plan.md:28`, `:46`, `:244` | Local drive and folder path of the owner's recordings | Replace with a placeholder; optionally scrub history |
| P3 | Info | `docs/01-plan.md:149`, `:203`, `:353`, `:395-405` | Names a sibling local project (`../rtsp-rust`, `rtspcam-*` crate paths) | Fine if that project is public or the name is harmless; otherwise reword as "an earlier project" |
| P4 | Low | `.gitignore` | No entries for `.claude/settings.local.json` or `CLAUDE.local.md` | Add both |
| R1 | Medium | `.github/workflows/release.yml:10-11`, `:23` | `contents: write` for the whole job, and `actions/checkout` keeps the token in `.git/config`, so every build script and proc macro of 350 dependencies runs with a token that can push code, move tags and edit releases | `persist-credentials: false` on checkout; build in a `contents: read` job and attach in a second job with `contents: write` |
| R2 | Low | `.github/workflows/release.yml:36` | `${{ github.ref_name }}` is pasted into a PowerShell script: a tag such as `v1$(…)` runs code. Only people who can push tags can do it | Pass it through `env:` (`TAG: ${{ github.ref_name }}`) and use `$env:TAG` |
| R3 | Low | `ci.yml:26,33,48`; `release.yml:23,29,53,61` | Actions pinned to moving tags (`@v4`, `@v2`), including the third-party `Swatinem/rust-cache` and `softprops/action-gh-release` in the job that holds a write token | Pin to full commit SHAs (with the tag in a comment); add Dependabot for `github-actions` |
| R4 | Low | `.github/workflows/release.yml:29` | The release build restores a cache (`rust-cache`) written by other runs | Drop `rust-cache` from the release workflow; a clean build per release is cheap enough |
| R5 | Info | release process | The exe is unsigned and published without a checksum or provenance | Publish a SHA-256 next to the exe; consider `actions/attest-build-provenance` |
| C1 | Low | `crates/xlive-app/src/ui/app.rs:300` | `Command::new("explorer.exe")` without a path. Rust searches the exe's own folder first, so an `explorer.exe` next to a portable `xlive-rust.exe` (for example in Downloads) runs instead | Use the full path (`%SystemRoot%\explorer.exe` via `GetWindowsDirectoryW` or the `SystemRoot` variable), or open the folder with `ShellExecuteW` |
| C2 | Low | process start (`crates/xlive-app/src/main.rs`) | DLL planting: glutin loads `opengl32.dll` by bare name (`LoadLibraryW`, glutin 0.32.3 `api/wgl/display.rs:63`), and `opengl32.dll` is not a KnownDLL, so a copy next to the exe is loaded first | Call `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` first thing in `main` (one small `unsafe` FFI call via `windows-sys`) |
| C3 | Info | `crates/xlive-core/src/wav/reader.rs:159-168` | The cue count comes from the file; it is capped by the chunk size, so the allocation is bounded by the file's real size (at most ~4 GB of chunk gives ~180 M cues) | Optionally cap at a sane maximum (e.g. 10 000), as nothing uses more than 125 |
| C4 | Info | `split_tab.rs:569`, `merge_tab.rs:328` | A scene or marker file chosen by the user is read whole, on the UI thread, without a size limit | Optionally refuse files over a few MB |
| D1 | Info | `Cargo.lock` | No RustSec vulnerability advisories. Unmaintained notices only: `chrono` 0.4.45 (RUSTSEC-2026-0543, our direct dependency and Slint's), `pin-utils` 0.1.1 (RUSTSEC-2026-0441, build-time via `slint-build`); `bincode`, `ttf-parser`, `zbus_names`, `zvariant(_derive)` are locked but not built for Windows | Nothing urgent; follow Slint's updates; consider `jiff` or `time` if chrono stays unmaintained |
| L1 | Info | `LICENSE`, `Cargo.toml` | GPL-3.0-or-later; all 350 Windows dependencies are compatible (MIT/Apache/BSD/Zlib/ISC/Unicode-3.0/MPL-2.0 `option-ext`; Slint under GPL-3.0-only) | None. The distributed exe is effectively GPL-3.0-only because of Slint, which the README already says |
| I1 | Info | repository | No `SECURITY.md`, no Dependabot, no `CODEOWNERS` | Add a short `SECURITY.md` (report privately via GitHub's private vulnerability reporting) and `.github/dependabot.yml` for `cargo` and `github-actions` |

## 1. Pre-publication hygiene

### 1.1 Secrets

Searched the working tree and `git log --all -p` for passwords, tokens, API keys, private keys,
`ghp_`/`github_pat_`, AWS keys, `.env`, `.pfx`/`.p12` and similar. The only hits are the GPL text,
the Windows Common Controls `publicKeyToken` in `res/app.manifest` (a public Microsoft value) and the
word "secrets" in prose. No workflow uses a secret other than the automatic `GITHUB_TOKEN`. There
is no code-signing certificate anywhere.

Every file that was ever committed is still in the tree (60 files); nothing was added and later
deleted, so there is no hidden content in old commits.

### 1.2 Personal data

| What | Where | Notes |
|---|---|---|
| Full name | commit author, `.claude/commands/release.md:73`, `Cargo.toml:10`, README links (`carl-eis/x-live-rust`) | Same as the GitHub account; expected for a public repository |
| Personal email address | author of all 22 commits, committer of 17 | See P1. The 5 merge commits made on GitHub have GitHub's noreply committer but still the personal author |
| Local recordings path | `docs/01-plan.md:28`, `:46`, `:244`, and in history | See P2 |
| Sibling project name | `docs/01-plan.md` (P3) | |
| Session IDs of real recordings (`5D094B71`, `5D094CD5`) | tests, `docs/` | Only encode a date and time; harmless |
| Screenshots | `docs/images/split.png`, `merge.png`, `split-maximised.png`, `split-maximised-before.png` | Checked: example paths `X:\X_LIVE`, `X:\Multitracks`, invented session and file names, generic channel names; PNG chunks are only `IHDR sRGB gAMA pHYs IDAT IEND`, no text or EXIF metadata |

No `C:\Users\…` path, machine name or email address appears in any tracked file. The README's
test example uses `D:\path\to\X_LIVE`.

### 1.3 Large and binary files

The largest blobs in the whole history are versions of `Cargo.lock` (~150 KB). The only binary files
are the two screenshots. Test data is generated in code (`crates/xlive-core/src/fixtures.rs`); the
tests that need real console recordings are `#[ignore]` and read them from `XLIVE_TEST_DATA`, so no
recording is in the repository.

### 1.4 `.gitignore` and tool folders

Ignored: `/target/`, `/sources/` (the upstream C clone), `*.log`, `.env`, `mise.local.toml`, editor
and OS files. Tracked under `.claude/` is only `commands/release.md`, a release procedure with
nothing private in it. Add `.claude/settings.local.json` and `CLAUDE.local.md` (P4). Consider also
`*.wav`, `*.WAV` and `SE_LOG.BIN` so a test recording can't be committed by mistake.

### 1.5 Licence

`LICENSE` is the GPL-3.0 text; `Cargo.toml` says GPL-3.0-or-later. The upstream C programs
(`pmaillot/X32-Behringer`) are GPL-3.0-or-later (their README, checked in `sources/`), so the port is
compatible, and the README and About box credit Patrick-Gilles Maillot. Dependency licences: see L1.
Because releases ship a binary, the GPL needs the source to be available; making the repository
public satisfies that for all releases.

### 1.6 CI workflows

- `ci.yml` is safe for a public repository: `pull_request` (not `pull_request_target`), so fork PRs
  run with a read-only token and no secrets; workflow-level `contents: read`.
- `release.yml` runs only on `v*` tag pushes and `workflow_dispatch`, both of which need write access;
  forks can't start it against this repository. Its risks are supply-chain ones (R1 to R4): a
  compromised dependency or action would run with a write token during a release. Example fix:

```yaml
jobs:
  build:
    permissions: { contents: read }
    steps:
      - uses: actions/checkout@<sha> # v4
        with: { persist-credentials: false }
      - name: Check the tag matches the workspace version
        if: startsWith(github.ref, 'refs/tags/v')
        shell: pwsh
        env: { TAG: "${{ github.ref_name }}" }
        run: |
          $v = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
          if ("v$v" -ne $env:TAG) { throw "tag $env:TAG does not match Cargo.toml version $v" }
      # test, build, check the runtime, upload-artifact …
  attach:
    needs: build
    if: startsWith(github.ref, 'refs/tags/v')
    permissions: { contents: write }
    steps:
      - uses: actions/download-artifact@<sha> # v4
      - uses: softprops/action-gh-release@<sha> # v2
```

After going public, also turn on branch protection for `master`, tag protection (rulesets) for
`v*`, and "Require approval for first-time contributors" for Actions (the default for public
repositories). These are GitHub settings and weren't checked here.

## 2. Code security

### 2.1 Untrusted input: WAV, RF64, `SE_LOG.BIN`, scene and marker files

Files on an SD card or chosen by the user are untrusted. Reviewed `wav/reader.rs`, `wav/take.rs`,
`wav/writer.rs`, `session.rs`, `scene.rs`, `markers.rs`, `merge/*`, `split/*`, `playback.rs`.

- **Chunk sizes** are checked against the remaining file length before use, including the 64-bit
  `ds64` size (`reader.rs:76`); `pos = start + size + size % 2` can't overflow because `size` fits in
  the file. A test covers an absurd `ds64` size.
- **`fmt `** rejects zero channels, a zero rate, unsupported formats and a `block_align` that
  doesn't match, so `frame_bytes` can't be 0 (no division by zero) and channel counts that overflow
  `u16` are refused.
- **`SE_LOG.BIN`** is size-checked (exactly 2048 bytes) from metadata before it is read, and the take
  and marker counts are checked against the table sizes before the tables are read
  (`session.rs:161-167`). Channels must be 8, 16 or 32, rates 44100 or 48000, take sizes whole
  frames, and the sum must match the length (in `u64`).
- **Takes** must match the log's format and size exactly before split or playback reads them, and a
  take that shrinks afterwards gives an I/O error, not a panic.
- **Scene lines** use `split_at_checked` (no panic on multi-byte text), and channel numbers are
  range-checked before indexing.
- **Markers** reject NaN, infinity and negatives, are limited to 100, and are checked against the
  session length before the `f64 -> u32` cast.
- **Allocations** follow real file sizes, not declared ones, except the cue list (C3), which is
  bounded by the file size anyway.
- **Panics:** outside tests, the only `unwrap`/`expect`/`panic!` are in `build.rs` and one
  `unreachable!` after an assignment (`playback.rs:171`). Jobs run on a worker thread and a panic is
  reported to the user instead of killing the app.

No integer overflow, out-of-bounds index or unbounded allocation reachable from a crafted file was
found.

### 2.2 Output names and paths

- Output file and folder names from channel names, scene names and the 16-byte session name go
  through `names::safe_name`: `< > : " / \ | ? *` and control characters become `_`, trailing dots
  and spaces are removed (so `..` becomes empty and falls back to `Ch NN`), device names (`CON`,
  `COM1`, `COM²`, …) get a `_` prefix, and the length is limited to 100 characters. There is no way
  to write outside the chosen output folder, or to an NTFS alternate data stream.
- **Nothing existing is overwritten.** Split creates a new folder with `create_dir` (numbered if the
  name is taken) and its files with `File::create_new`; merge builds `<ID>.part` (skipping IDs that
  exist with or without `.part`) and writes with `File::create_new`.
- **Clean-up only touches what the job created.** Split deletes the files it listed and then calls
  `remove_dir`, which fails (and keeps the folder) if something else was put there. Merge calls
  `remove_dir_all` only on the `.part` folder it created itself; Rust's `remove_dir_all` is not
  vulnerable to the symlink race of CVE-2022-21658 on the pinned toolchain.
- Split refuses an output folder inside a session (`check_output_place`, using canonical paths).
- **Renaming a session** writes only the 16 name bytes of an `SE_LOG.BIN` that first passed full
  validation, after the user confirms, and reads the file back to check it.

### 2.3 `unsafe`, FFI, Windows API

No `unsafe` in the project's code (`unsafe_op_in_unsafe_fn = "deny"` and
`undocumented_unsafe_blocks` are set). Windows integration is through crates (Slint/winit, `rfd`,
`cpal`, `fs4`, `directories`). The manifest asks for `asInvoker` (no elevation) and long-path
support. The C runtime is linked statically. See C2 for DLL search order.

### 2.4 Processes, network, telemetry

- One process is started: `explorer.exe <folder>` to show the output or logs folder (C1). The path is
  passed as a single argument; it is the user's own folder, so argument injection is not a concern.
- No network code: no HTTP, TLS or socket crates are built for Windows, no update check, no
  telemetry. (`webbrowser` is pulled in by Slint's winit backend; the app never opens a URL.)

### 2.5 Settings and logs

- `config.json` in `%APPDATA%\XLiveRust` holds folder paths, split options and channel presets; no
  credentials. It is saved by writing `config.json.tmp`, copying the old file to `.bak` and renaming,
  and a damaged file is kept as `.bad` while defaults are used. A newer schema version is refused
  instead of being overwritten.
- Logs in `%LOCALAPPDATA%\XLiveRust\logs` (7 daily files) contain folder paths, which can include the
  Windows user name. They stay local; mention it if users are asked to attach logs to issues.
- `XLIVE_LOG` only sets the log level.

### 2.6 Dependencies

`cargo audit` is not installed, and installing it into a scratch folder was blocked, so the RustSec
database (`rustsec/advisory-db`, cloned on 2026-12-04) was matched against `Cargo.lock` with a small
script that applies each advisory's `patched` and `unaffected` ranges. Result: **no vulnerability
advisories**, only the unmaintained notices in D1. Yanked versions were not checked (that needs the
crates.io index); run `cargo audit` or `cargo deny check` once in CI to cover that and to keep
checking. Every dependency comes from crates.io (no git or path sources other than our own crates),
and `--locked` is used in CI and release builds.
