//! Safe and unique Windows file names.

use std::collections::HashSet;

/// Long enough for any real name, short enough to leave room in a path.
const MAX_CHARS: usize = 100;

/// Turns `text` into a name that Windows accepts, with or without an extension added. Illegal
/// characters become `_`. The result is empty if nothing usable is left.
pub fn safe_name(text: &str) -> String {
    let replaced: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .take(MAX_CHARS)
        .collect();
    // Windows drops dots and spaces at the end.
    let name = replaced.trim_end_matches(['.', ' ']);
    if is_reserved(name) {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

/// Whether `name` means a device, such as `CON`. An extension doesn't change that.
fn is_reserved(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default();
    let base = base.trim_end().to_uppercase();
    if matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let number = base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"));
    let mut digits = number.unwrap_or_default().chars();
    // Windows also counts the superscript digits.
    matches!(digits.next(), Some('1'..='9' | '¹' | '²' | '³')) && digits.next().is_none()
}

/// `name`, then `name (2)`, `name (3)` and so on.
pub fn numbered(name: &str) -> impl Iterator<Item = String> {
    (1u64..).map(move |n| match n {
        1 => name.to_owned(),
        n => format!("{name} ({n})"),
    })
}

/// Hands out names that differ from each other, ignoring case as Windows does.
#[derive(Debug, Default)]
pub struct UniqueNames(HashSet<String>);

impl UniqueNames {
    /// `name`, or `name` with a number if it was handed out before.
    pub fn claim(&mut self, name: &str) -> String {
        numbered(name)
            .find(|candidate| self.0.insert(candidate.to_lowercase()))
            .unwrap_or_else(|| name.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn illegal_characters_are_replaced() {
        assert_eq!(safe_name("Kick"), "Kick");
        assert_eq!(safe_name("  Gtr L/R: \"DI\"? "), "Gtr L_R_ _DI__");
        assert_eq!(safe_name("a\tb\nc"), "a_b_c");
        assert_eq!(safe_name("Vox 1. . ."), "Vox 1");
        assert_eq!(safe_name("Överklang 鼓"), "Överklang 鼓");
        assert_eq!(safe_name(" .. "), "");
        assert_eq!(safe_name(&"x".repeat(500)).len(), MAX_CHARS);
    }

    #[test]
    fn device_names_are_changed() {
        for name in ["CON", "nul", "Com1", "LPT9", "aux.left", "COM²", "con .x"] {
            assert_eq!(safe_name(name), format!("_{name}"));
        }
        for name in ["Conga", "COM", "COM0", "COM10", "LPTX"] {
            assert_eq!(safe_name(name), name);
        }
    }

    #[test]
    fn duplicates_get_a_number() {
        let mut names = UniqueNames::default();
        assert_eq!(names.claim("Vox"), "Vox");
        assert_eq!(names.claim("VOX"), "VOX (2)");
        assert_eq!(names.claim("Vox (2)"), "Vox (2) (2)");
        assert_eq!(names.claim("vox"), "vox (3)");
    }
}
