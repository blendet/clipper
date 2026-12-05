//! Hotkey strings ("Alt+F10", "F8", "Ctrl+Numpad5") <-> Win32 virtual-key codes.
//! Shared by the recorder (RegisterHotKey) and the library (key capture + availability check).

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

/// Named keys besides letters, digits and F-keys: (name used in config, virtual-key code).
const NAMED: &[(&str, u32)] = &[
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("PrintScreen", 0x2C),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Pause", 0x13),
    ("ScrollLock", 0x91),
    ("NumpadMultiply", 0x6A),
    ("NumpadAdd", 0x6B),
    ("NumpadSubtract", 0x6D),
    ("NumpadDecimal", 0x6E),
    ("NumpadDivide", 0x6F),
    (";", 0xBA),
    ("=", 0xBB),
    (",", 0xBC),
    ("-", 0xBD),
    (".", 0xBE),
    ("/", 0xBF),
    ("`", 0xC0),
    ("[", 0xDB),
    ("\\", 0xDC),
    ("]", 0xDD),
    ("'", 0xDE),
];

/// Media / volume keys: a keyboard sends these instead of F-keys when its Fn lock is off.
pub const MEDIA_KEYS: &[(u32, &str)] = &[
    (0xAD, "mute"),
    (0xAE, "volume down"),
    (0xAF, "volume up"),
    (0xB0, "next track"),
    (0xB1, "previous track"),
    (0xB2, "stop"),
    (0xB3, "play/pause"),
    (0xB4, "mail"),
    (0xB5, "media"),
    (0xB6, "app 1"),
    (0xB7, "app 2"),
    (0xA6, "browser back"),
    (0xA7, "browser forward"),
    (0xA8, "browser refresh"),
    (0xAA, "browser search"),
    (0xAC, "browser home"),
];

/// Config name of a virtual-key code, e.g. 0x77 -> "F8". None for keys that can't be a hotkey.
pub fn key_name(vk: u32) -> Option<String> {
    match vk {
        0x70..=0x87 => Some(format!("F{}", vk - 0x70 + 1)),
        0x30..=0x39 | 0x41..=0x5A => Some(char::from_u32(vk)?.to_string()),
        0x60..=0x69 => Some(format!("Numpad{}", vk - 0x60)),
        _ => NAMED.iter().find(|(_, v)| *v == vk).map(|(n, _)| n.to_string()),
    }
}

/// Virtual-key code for a config name (case-insensitive), e.g. "f8" -> 0x77.
pub fn key_code(name: &str) -> Option<u32> {
    let k = name.trim();
    let lower = k.to_ascii_lowercase();
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then_some(0x70 + n - 1);
    }
    if let Some(n) = lower.strip_prefix("numpad").and_then(|n| n.parse::<u32>().ok()) {
        return (n <= 9).then_some(0x60 + n);
    }
    if k.chars().count() == 1 {
        let c = k.chars().next()?.to_ascii_uppercase();
        if c.is_ascii_alphanumeric() {
            return Some(c as u32);
        }
    }
    // Older spellings still accepted.
    let alias = match lower.as_str() {
        "ins" => "insert",
        "del" => "delete",
        "pgup" => "pageup",
        "pgdn" => "pagedown",
        "prtsc" => "printscreen",
        "backquote" => "`",
        other => other,
    };
    NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(alias)).map(|(_, v)| *v)
}

/// "Ctrl+Alt+F8" -> (MOD_* bits incl. MOD_NOREPEAT, virtual-key code).
pub fn parse(s: &str) -> Option<(u32, u32)> {
    let mut mods = MOD_NOREPEAT;
    let mut key = None;
    // Split on '+' but keep a literal "+" key out of it (not supported as a hotkey anyway).
    for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "windows" => mods |= MOD_WIN,
            _ => {
                if key.is_some() {
                    return None;
                }
                key = Some(key_code(part)?);
            }
        }
    }
    key.map(|k| (mods, k))
}

/// Builds the config string, modifiers in a fixed order: "Ctrl+Alt+Shift+F8".
pub fn format(mods: u32, vk: u32) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if mods & MOD_CONTROL != 0 {
        parts.push("Ctrl".into());
    }
    if mods & MOD_ALT != 0 {
        parts.push("Alt".into());
    }
    if mods & MOD_SHIFT != 0 {
        parts.push("Shift".into());
    }
    if mods & MOD_WIN != 0 {
        parts.push("Win".into());
    }
    parts.push(key_name(vk)?);
    Some(parts.join("+"))
}

/// Same hotkey regardless of spelling ("alt+f9" == "Alt+F9").
pub fn same(a: &str, b: &str) -> bool {
    match (parse(a), parse(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a.eq_ignore_ascii_case(b),
    }
}

/// True for keys that would catch normal typing if used without a modifier.
pub fn needs_modifier(vk: u32) -> bool {
    !(matches!(vk, 0x70..=0x87 | 0x60..=0x69 | 0x6A..=0x6F | 0x13 | 0x91 | 0x2C | 0x2D | 0x24 | 0x23 | 0x21 | 0x22))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let (m, k) = parse("Alt+F10").unwrap();
        assert_eq!(k, 0x79);
        assert!(m & MOD_ALT != 0);
        assert_eq!(parse("F8").unwrap(), (MOD_NOREPEAT, 0x77));
        assert_eq!(parse("ctrl+shift+s").unwrap().1, 'S' as u32);
        assert_eq!(parse("Ctrl+Numpad5").unwrap().1, 0x65);
        assert_eq!(parse("Alt+[").unwrap().1, 0xDB);
        assert!(parse("Alt+Nope").is_none());
        assert!(parse("Alt").is_none());
        assert_eq!(format(MOD_CONTROL | MOD_ALT, 0x77).unwrap(), "Ctrl+Alt+F8");
        assert!(same("alt+f9", "Alt+F9"));
        assert!(!needs_modifier(0x77));
        assert!(needs_modifier('K' as u32));
    }
}
