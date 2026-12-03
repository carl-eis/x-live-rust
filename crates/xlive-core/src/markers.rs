//! Session markers as text.

use std::fmt::Write as _;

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
}
