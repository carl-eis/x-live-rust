//! A REAPER project for the files of a split session: one track per file, each with the whole file
//! as one item from the start, and the session's markers.
//!
//! The project refers to the files by their names only. REAPER looks for them next to the project,
//! so the folder can be moved or copied as a whole.

use std::fmt::Write as _;

pub(super) const EXTENSION: &str = "RPP";

/// One track.
#[derive(Debug)]
pub(super) struct Track<'a> {
    pub(super) name: &'a str,
    /// The WAV file's name, in the project's folder.
    pub(super) file: String,
}

/// The project's text. `frames` is the session's length and `markers` are frame positions.
pub(super) fn project(
    tracks: &[Track<'_>],
    sample_rate: u32,
    frames: u32,
    markers: &[u32],
) -> String {
    let rate = f64::from(sample_rate);
    let seconds = |frame: u32| f64::from(frame) / rate;
    let mut out = String::new();
    // Writing to a string can't fail.
    let _ = writeln!(out, "<REAPER_PROJECT 0.1 \"6.0\" 0");
    let _ = writeln!(out, "  SAMPLERATE {sample_rate} 0 0");
    for (number, &marker) in (1..).zip(markers) {
        let _ = writeln!(out, "  MARKER {number} {:.6} \"\" 0", seconds(marker));
    }
    for track in tracks {
        let _ = writeln!(out, "  <TRACK");
        let _ = writeln!(out, "    NAME {}", quoted(track.name));
        let _ = writeln!(out, "    <ITEM");
        let _ = writeln!(out, "      POSITION 0");
        let _ = writeln!(out, "      LENGTH {:.6}", seconds(frames));
        let _ = writeln!(out, "      NAME {}", quoted(&track.file));
        let _ = writeln!(out, "      <SOURCE WAVE");
        let _ = writeln!(out, "        FILE {}", quoted(&track.file));
        let _ = writeln!(out, "      >");
        let _ = writeln!(out, "    >");
        let _ = writeln!(out, "  >");
    }
    out.push_str(">\n");
    out
}

/// REAPER has no escapes: a string is quoted with a character it doesn't contain. File names can't
/// contain `"`, but take no chances.
fn quoted(text: &str) -> String {
    let quote = ['"', '\'', '`']
        .into_iter()
        .find(|&q| !text.contains(q))
        .unwrap_or('"');
    let text: String = text.chars().filter(|&c| c != quote).collect();
    format!("{quote}{text}{quote}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_track_per_file_and_the_markers() {
        let tracks = [
            Track {
                name: "01_Kick",
                file: "01_Kick.wav".to_owned(),
            },
            Track {
                name: "05-06_Keys",
                file: "05-06_Keys.wav".to_owned(),
            },
        ];
        let text = project(&tracks, 48000, 96000, &[480, 72000]);
        let expected = r#"<REAPER_PROJECT 0.1 "6.0" 0
  SAMPLERATE 48000 0 0
  MARKER 1 0.010000 "" 0
  MARKER 2 1.500000 "" 0
  <TRACK
    NAME "01_Kick"
    <ITEM
      POSITION 0
      LENGTH 2.000000
      NAME "01_Kick.wav"
      <SOURCE WAVE
        FILE "01_Kick.wav"
      >
    >
  >
  <TRACK
    NAME "05-06_Keys"
    <ITEM
      POSITION 0
      LENGTH 2.000000
      NAME "05-06_Keys.wav"
      <SOURCE WAVE
        FILE "05-06_Keys.wav"
      >
    >
  >
>
"#;
        assert_eq!(text, expected);
    }

    #[test]
    fn quotes_with_a_character_the_text_does_not_have() {
        assert_eq!(quoted("Lead vox"), "\"Lead vox\"");
        assert_eq!(quoted("12\" snare"), "'12\" snare'");
        assert_eq!(quoted("a\"b'c"), "`a\"b'c`");
        assert_eq!(quoted("a\"b'c`d"), "\"ab'c`d\"");
    }
}
