//! Turns the foreground program into a tidy folder name, so clips are grouped per game.

/// Known executables. Lower-case exe name -> display name.
const KNOWN: &[(&str, &str)] = &[
    ("cs2.exe", "Counter-Strike 2"),
    ("csgo.exe", "Counter-Strike 2"),
    ("valorant-win64-shipping.exe", "VALORANT"),
    ("fortniteclient-win64-shipping.exe", "Fortnite"),
    ("r5apex.exe", "Apex Legends"),
    ("r5apex_dx12.exe", "Apex Legends"),
    ("overwatch.exe", "Overwatch 2"),
    ("leagueclient.exe", "League of Legends"),
    ("league of legends.exe", "League of Legends"),
    ("rocketleague.exe", "Rocket League"),
    ("gtav.exe", "GTA V"),
    ("gta5.exe", "GTA V"),
    ("gta5_enhanced.exe", "GTA V"),
    ("rdr2.exe", "Red Dead Redemption 2"),
    ("minecraft.windows.exe", "Minecraft"),
    ("robloxplayerbeta.exe", "Roblox"),
    ("cod.exe", "Call of Duty"),
    ("cod24.exe", "Call of Duty"),
    ("blackops6.exe", "Call of Duty"),
    ("marvel-win64-shipping.exe", "Marvel Rivals"),
    ("rainbowsix.exe", "Rainbow Six Siege"),
    ("rainbowsix_be.exe", "Rainbow Six Siege"),
    ("rainbowsix_vulkan.exe", "Rainbow Six Siege"),
    ("dota2.exe", "Dota 2"),
    ("tslgame.exe", "PUBG"),
    ("eldenring.exe", "Elden Ring"),
    ("cyberpunk2077.exe", "Cyberpunk 2077"),
    ("thefinals.exe", "THE FINALS"),
    ("deadlock.exe", "Deadlock"),
    ("project8.exe", "Deadlock"),
    ("bf6.exe", "Battlefield 6"),
    ("arc-win64-shipping.exe", "ARC Raiders"),
];

/// Programs that mean "not in a game".
const DESKTOP: &[&str] = &["explorer.exe", "searchhost.exe", "startmenuexperiencehost.exe", "shellexperiencehost.exe", "lockapp.exe"];

/// Picks the folder name for a clip from the foreground program.
pub fn game_name(exe_path: Option<&str>, window_title: &str) -> String {
    let exe = exe_path
        .and_then(|p| p.rsplit(['\\', '/']).next())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if let Some((_, name)) = KNOWN.iter().find(|(e, _)| *e == exe) {
        return (*name).to_string();
    }
    if exe.is_empty() && window_title.trim().is_empty() || DESKTOP.contains(&exe.as_str()) {
        return "Desktop".into();
    }
    // Unknown program: a short window title usually is the game name ("Hollow Knight").
    let title = window_title.trim();
    let name = if !title.is_empty() && title.chars().count() <= 40 && !title.contains(" - ") {
        title.to_string()
    } else if !exe.is_empty() {
        prettify_exe(exe_path.and_then(|p| p.rsplit(['\\', '/']).next()).unwrap_or(&exe))
    } else {
        title.chars().take(40).collect()
    };
    let clean = sanitize_folder(&name);
    if clean.is_empty() { "Other".into() } else { clean }
}

/// "FortniteClient-Win64-Shipping.exe" -> "FortniteClient"
fn prettify_exe(exe: &str) -> String {
    let stem = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe);
    let stem = stem
        .split("-Win64")
        .next()
        .unwrap_or(stem)
        .trim_end_matches("_Shipping")
        .trim_end_matches("-Shipping");
    let name = stem.replace(['_'], " ");
    let mut chars = name.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => name,
    }
}

/// Removes characters Windows does not allow in folder names.
pub fn sanitize_folder(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { ' ' } else { c })
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    cleaned.trim_matches(['.', ' ']).chars().take(60).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(game_name(Some(r"C:\Games\cs2.exe"), "Counter-Strike 2"), "Counter-Strike 2");
        assert_eq!(game_name(Some(r"C:\x\VALORANT-Win64-Shipping.exe"), "VALORANT  "), "VALORANT");
        assert_eq!(game_name(Some(r"C:\Windows\explorer.exe"), ""), "Desktop");
        assert_eq!(game_name(Some(r"C:\g\Hollow Knight.exe"), "Hollow Knight"), "Hollow Knight");
        assert_eq!(game_name(Some(r"C:\g\Foo-Win64-Shipping.exe"), "Some long title - with dash"), "Foo");
        assert_eq!(sanitize_folder("a:b?c"), "a b c");
    }
}
