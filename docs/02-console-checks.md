# 02: Console checks

The checks that need an X32 or M32 with an X-Live card (`01-plan.md`, Phase 5 step 4 and Phase 6).
Fill in each result when it has been done. Until the first one passes, merge must not be released
(`01-plan.md`, section 6), and the Merge tab says that merged sessions are untested.

**State on 2026-12-03: none done yet.**

## How to make the test sessions

Use a spare SD card, formatted in the console. Never test on a card that holds recordings you need.

1. Export a few WAV files from a DAW, or split a console recording with the Split tab.
2. In the Merge tab, add them, give the session a name and two or three markers, and choose the
   card's `X_LIVE` folder as the output.
3. Put the card in the console and open the X-Live screen (**Utility > Card**, or the SD card page,
   depending on the firmware).

Write down the console model, firmware version and X-Live firmware version with the results.

## Results

| # | Check | How | Result |
|---|---|---|---|
| 1 | **First test:** a small merged session loads and plays | 8 channels, under a minute, no name or markers | Not done |
| 2 | 8 channels, right channels | Different, recognisable audio on each channel (for example, a count "one" to "eight"); route the card to the channels and listen to each | Not done |
| 3 | 16 channels, right channels | As 2 | Not done |
| 4 | 32 channels, right channels | As 2; also a session that uses only some of the 32 (the rest are silent) | Not done |
| 5 | Name shows | A session named with 16 characters, and one unnamed | Not done |
| 6 | Markers show and can be jumped to | Three markers at known times | Not done |
| 7 | More than one take plays across the join | A merged session over 4 GB (for example 32 channels and 20 minutes); play through the join, at 0xFFFF0000 bytes / (32 × 4 × 48000) ≈ 11 min 39 s | Not done |
| 8 | A session renamed by the app still loads | Rename a console recording on the card with the Split tab, then load it | Not done |
| 9 | Date and time show correctly | Compare with the time the merge was started (local time) | Not done |
| 10 | 44.1 kHz session plays at the right speed | Console set to 44.1 kHz | Not done |
| 11 | A session recorded with a name and markers | Record one on the console, then run the Phase 1 to 3 checks on it (`01-plan.md`, section 0) | Not done |
| 12 | A recording over 4 GB | Record one on the console if practical, then split it | Not done |
| 13 | RF64 output opens in a DAW | Split a session so that one file is over 4 GB (a stereo pair of a long session), and open it | Not done |

Console: _model, firmware, X-Live firmware_

## Already checked without a console

These lower the risk, but don't replace the checks above.

- For the same input, merge writes the same bytes as `X32Wav_Xlive.c`: the real C tool, built with
  gcc in WSL, merged 5, 16 and 27 generated 24-bit files with a name and markers, and
  `cargo test -p xlive-core c_tool_session -- --ignored` found every byte of `SE_LOG.BIN` and the
  take identical (`XLIVE_C_SESSION` points at the C tool's session).
- Split a console recording (`5D094B71`, 16 channels), then merge the 16 files in the GUI: the take
  holds the same audio bytes as the console's, the same header apart from the filler in the JUNK
  area, and `SE_LOG.BIN` has the same channels, rate, take size and length.
- The take header merge writes matches all 9 console recordings, apart from the JUNK filler
  (Phase 1).
