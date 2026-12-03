---
description: Cut a release - analyse changes since the last tag, bump the version, commit, tag, push to master and publish GitHub release notes
argument-hint: "[patch|minor|major] (optional; overrides the inferred bump)"
allowed-tools: Bash(git:*), Bash(gh:*), Bash(cargo:*), Bash(grep:*), Bash(sed:*), Read, Edit, Grep, Glob
---

Cut a new release of X-Live Rust. Work through the steps in order and stop to ask the user if
anything looks wrong (failing build, unexpected branch, ambiguous bump, conflicts on push).

Requested bump override: `$ARGUMENTS` (empty means infer it in step 2).

## 0. Merge must be safe to release

`docs/01-plan.md` (section 6) says: do not release merge until the console accepts it. Read
`docs/02-console-checks.md`. If the first console test (a small merged session loads and plays on
the X32) is not recorded as passed, stop and ask the user whether to release anyway; the release
notes must then say clearly that merged sessions are untested on a console.

## 1. Analyse the changes since the last release

- `git fetch origin --tags` so the tags and `origin/master` are current.
- Find the last release tag: `git tag --sort=-v:refname | head -1` (tags look like `v0.1.0`). There
  may be none yet.
- Confirm you are on `master` (`git branch --show-current`) and that it is not behind
  `origin/master`. If you are on another branch, stop and ask the user how to proceed.
- Review what changed: `git log <last-tag>..HEAD --oneline --no-merges`, the merged PRs in
  `git log <last-tag>..HEAD --merges --oneline`, `git diff <last-tag>..HEAD --stat`, and the diffs
  of anything whose effect on users isn't clear from the commit message.
- Include uncommitted work too: `git status` and `git diff`. These changes are committed in step 3.
- If there is nothing new since the last tag, stop and tell the user.

## 2. Decide the version and bump it

The version lives in one place: `version` under `[workspace.package]` in the root `Cargo.toml`.
Both crates inherit it.

Pick the bump (unless `$ARGUMENTS` names one). Before 1.0.0:

- **patch** (default): fixes, docs, CI, refactors, dependency updates.
- **minor**: a user-visible feature, or a change to the settings file that older versions can't read.

State the chosen version and a one-line reason before editing. Then update:

- `Cargo.toml`: `[workspace.package] version`.
- `Cargo.lock`: `cargo update --workspace` (check `git diff Cargo.lock` touches only our crates).
- `README.md` and `docs/01-plan.md` (section 0) where they name the current version or release.
- `git grep -n "<old-version>" -- ':!Cargo.lock'` for anything else; leave history alone.

Run `cargo check --workspace --locked`.

## 3. Commit

- Commit uncommitted real work first, in its own commit with a conventional message. Never commit
  secrets, build output or scratch files.
- The bump commit message is exactly `chore: release vX.Y.Z`.

## 4. Tag

- `git tag -a vX.Y.Z -m "vX.Y.Z"` on the release commit. The release workflow
  (`.github/workflows/release.yml`) fails if the tag doesn't match the `Cargo.toml` version.

## 5. Push and create the GitHub release

- `git push origin master`, then `git push origin vX.Y.Z`. The tag starts the release workflow,
  which tests, builds `xlive-rust.exe`, checks it needs no Visual C++ runtime, and attaches it to
  the release.
- Write the notes to a temp file and run
  `gh release create vX.Y.Z --title "vX.Y.Z" --notes-file <file> --verify-tag`.
- Notes: a one-line summary; `## Features` and/or `## Fixes` with bold-led bullets written for
  users; `## Download`: `xlive-rust.exe`, a portable exe for 64-bit Windows 10 and 11 with nothing
  to install. It is unsigned, so SmartScreen may warn: **More info > Run anyway**. Then any known
  limits (for example, merged sessions not yet tested on a console), and
  `**Full changelog:** https://github.com/carl-eis/x-live-rust/compare/<last-tag>...vX.Y.Z`.
- Report back: the version and why, the commits, the release URL, and the workflow run
  (`gh run list --workflow release.yml --limit 1`).
