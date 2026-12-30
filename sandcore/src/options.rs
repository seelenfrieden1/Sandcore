//! The background profile. Every key and range is from Horizon's
//! `crates/horizon-client-render/src/options_file.rs` at the pinned commit.
use std::fmt::Write as _;

pub const BACKGROUND: &[(&str, &str)] = &[
    ("maxFps", "10"),            // 10 is the lowest the game accepts
    ("renderDistance", "2"),     // 2..=128
    ("simulationDistance", "5"), // 5..=32
    ("soundCategory_master", "0.0"),
    ("graphicsPreset", "\"custom\""), // so the game does not treat these as a named preset
    ("renderClouds", "\"false\""),
    ("particles", "2"), // minimal
    ("entityShadows", "false"),
    ("ao", "false"),
    ("biomeBlendRadius", "0"),
    ("entityDistanceScaling", "0.5"),
    ("mipmapLevels", "0"),
    ("weatherRadius", "3"),
    ("menuBackgroundBlurriness", "0"),
    // A tile without the focus must keep playing.
    ("pauseOnLostFocus", "false"),
    ("fullscreen", "false"),
];

/// Applies `changes` to the text of an `options.txt` and keeps every other line.
pub fn merge(text: &str, changes: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let key = line.split(':').next().unwrap_or_default();
        if !changes.iter().any(|(k, _)| *k == key) {
            out.push_str(line);
            out.push('\n');
        }
    }
    for (key, value) in changes {
        let _ = writeln!(out, "{key}:{value}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_known_keys_and_keeps_the_rest() {
        let old = "version:4000\nmaxFps:120\nkey_key.jump:key.keyboard.j\nlang:de_de\n";
        let new = merge(old, BACKGROUND);
        assert!(new.starts_with("version:4000\nkey_key.jump:key.keyboard.j\nlang:de_de\n"));
        assert_eq!(new.matches("maxFps:").count(), 1);
        assert!(new.contains("maxFps:10\n"));
        assert_eq!(merge(&new, BACKGROUND), new);
    }

    #[test]
    fn works_without_a_file() {
        assert_eq!(merge("", &[("maxFps", "10")]), "maxFps:10\n");
    }
}
