//! Session markers as text.

use std::fmt::Write as _;

use crate::session::MAX_MARKERS;

/// One marker per line, in seconds. Six decimals are enough to find the exact frame again.
pub fn to_text(frames: &[u32], sample_rate: u32) -> String {
    let mut out = String::new();
    for &frame in frames {
        let seconds = f64::from(frame) / f64::from(sample_rate);
        // Writing to a string can't fail.
        let _ = writeln!(out, "{seconds:.6}");
    }
    out
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MarkerError {
    #[error("\"{0}\" is not a number of seconds")]
    NotANumber(String),
    #[error("a marker can't be before the start ({0} s)")]
    Negative(f64),
    #[error("there are {0} markers, but a session can have at most 100")]
    TooMany(usize),
    #[error("the marker at {seconds} s is past the end of the session ({length:.3} s)")]
    PastEnd { seconds: f64, length: f64 },
}

/// Reads marker times in seconds, separated by commas, semicolons, spaces or new lines. A decimal
/// point must be a dot, because a comma separates markers.
pub fn parse(text: &str) -> Result<Vec<f64>, MarkerError> {
    let words = text.split(|c: char| c == ',' || c == ';' || c.is_whitespace());
    let mut seconds = Vec::new();
    for word in words.filter(|word| !word.is_empty()) {
        let value: f64 = word
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite())
            .ok_or_else(|| MarkerError::NotANumber(word.to_owned()))?;
        if value < 0.0 {
            return Err(MarkerError::Negative(value));
        }
        seconds.push(value);
    }
    if seconds.len() > MAX_MARKERS {
        return Err(MarkerError::TooMany(seconds.len()));
    }
    Ok(seconds)
}

/// Turns marker times into sorted frame positions inside a session of `frames` frames. Each is
/// rounded to the nearest frame, so times from [`to_text`] give back the same frames.
pub fn to_frames(seconds: &[f64], sample_rate: u32, frames: u32) -> Result<Vec<u32>, MarkerError> {
    if seconds.len() > MAX_MARKERS {
        return Err(MarkerError::TooMany(seconds.len()));
    }
    let rate = f64::from(sample_rate);
    let mut out = Vec::with_capacity(seconds.len());
    for &value in seconds {
        if !value.is_finite() {
            return Err(MarkerError::NotANumber(value.to_string()));
        }
        if value < 0.0 {
            return Err(MarkerError::Negative(value));
        }
        let frame = (value * rate).round();
        if frame >= f64::from(frames) {
            return Err(MarkerError::PastEnd {
                seconds: value,
                length: f64::from(frames) / rate,
            });
        }
        out.push(frame as u32);
    }
    out.sort_unstable();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_seconds_that_lead_back_to_the_frame() {
        assert_eq!(to_text(&[0, 72000], 48000), "0.000000\n1.500000\n");
        assert_eq!(to_text(&[], 48000), "");
        for rate in [44100, 48000] {
            for frame in [1, 12_345_677, u32::MAX] {
                let seconds: f64 = to_text(&[frame], rate).trim().parse().unwrap();
                assert_eq!((seconds * f64::from(rate)).round() as u32, frame);
            }
        }
    }

    #[test]
    fn parses_lists_in_any_separator() {
        assert_eq!(parse("").unwrap(), Vec::<f64>::new());
        assert_eq!(parse(" \n ").unwrap(), Vec::<f64>::new());
        assert_eq!(parse("1.2, 15 63.5").unwrap(), [1.2, 15.0, 63.5]);
        assert_eq!(
            parse("1.2,15,\r\n63.5;\t0").unwrap(),
            [1.2, 15.0, 63.5, 0.0]
        );
        assert_eq!(parse("2e1").unwrap(), [20.0]);
        assert_eq!(parse("1,5 x"), Err(MarkerError::NotANumber("x".into())));
        assert_eq!(parse("inf"), Err(MarkerError::NotANumber("inf".into())));
        assert_eq!(parse("-1"), Err(MarkerError::Negative(-1.0)));
        let many = vec!["1"; 101].join(",");
        assert_eq!(parse(&many), Err(MarkerError::TooMany(101)));
        assert_eq!(parse(&many[2..]).unwrap().len(), 100);
    }

    #[test]
    fn frames_are_rounded_sorted_and_inside_the_session() {
        assert_eq!(
            to_frames(&[2.0, 0.5, 0.0], 48000, 96001).unwrap(),
            [0, 24000, 96000]
        );
        // 1/3 s at 44.1 kHz is 14700 frames; 0.00001 s is half a frame.
        assert_eq!(
            to_frames(&[1.0 / 3.0, 0.000_011_4], 44100, 44100).unwrap(),
            [1, 14700]
        );
        assert_eq!(
            to_frames(&[2.0], 48000, 96000),
            Err(MarkerError::PastEnd {
                seconds: 2.0,
                length: 2.0
            })
        );
        assert_eq!(
            to_frames(&[-0.1], 48000, 10),
            Err(MarkerError::Negative(-0.1))
        );
        assert_eq!(
            to_frames(&[1.0; 101], 48000, 96000),
            Err(MarkerError::TooMany(101))
        );
    }

    #[test]
    fn markers_survive_a_round_trip_through_text() {
        for rate in [44100, 48000] {
            let frames = [0, 1, 4799, 12_345_677, 99_999_999];
            let seconds = parse(&to_text(&frames, rate)).unwrap();
            assert_eq!(to_frames(&seconds, rate, 100_000_000).unwrap(), frames);
        }
    }
}
