//! Parses hotkey strings like "Alt+F10" or "F8" into Win32 RegisterHotKey arguments.
//! The key-name table lives in clipper_common so the library's key capture uses the same names.

use windows::Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS;

pub fn parse(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    clipper_common::hotkeys::parse(s).map(|(m, k)| (HOT_KEY_MODIFIERS(m), k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_NOREPEAT};
    #[test]
    fn parses() {
        let (m, k) = parse("Alt+F10").unwrap();
        assert_eq!(k, 0x79);
        assert!(m.0 & MOD_ALT.0 != 0);
        let (m, k) = parse("F8").unwrap();
        assert_eq!((m, k), (MOD_NOREPEAT, 0x77));
        assert!(parse("Alt+Nope").is_none());
    }
}
