//! First guess of the channel for a program nobody has placed yet.
const CHAT: &[&str] = &["discord", "discordptb", "discordcanary", "vesktop", "legcord", "ts3client_win64", "ts3client_win32", "teamspeak", "ms-teams", "teams", "skype", "zoom", "mumble", "guilded", "slack", "telegram", "whatsapp", "whatsapp.root", "element", "ciscocollabhost", "webex", "steamwebhelper"];
const MEDIA: &[&str] = &[
    "spotify", "chrome", "msedge", "msedgewebview2", "firefox", "opera", "opera_gx", "brave", "vivaldi", "arc", "zen", "thorium", "vlc", "mpc-hc64", "mpc-be64", "mpv", "potplayermini64", "potplayer", "foobar2000",
    "itunes", "applemusic", "appletv", "wmplayer", "microsoft.media.player", "music.ui", "video.ui", "deezer", "tidal", "tidalplayer", "stremio", "stremio-runtime", "stremio-shell-ng", "netflix", "plex", "plexamp", "kodi", "winamp", "aimp", "musicbee", "anghami", "youtube music", "crunchyroll", "twitch",
];
const GAME: &[&str] = &["robloxplayerbeta", "javaw", "minecraft.windows", "fivem", "fivem_gtaprocess", "valorant-win64-shipping", "league of legends", "cs2", "r5apex", "r5apex_dx12", "fortniteclient-win64-shipping", "rocketleague", "gta5", "gta5_enhanced", "overwatch", "cod", "rustclient", "tslgame", "dota2", "eldenring"];
const GAME_DIRS: &[&str] = &["\\steamapps\\common\\", "\\epic games\\", "\\riot games\\", "\\xboxgames\\", "\\ea games\\", "\\origin games\\", "\\ubisoft game launcher\\games\\", "\\gog galaxy\\games\\", "\\gog games\\", "\\rockstar games\\", "\\battle.net\\", "\\call of duty", "\\games\\", "\\roblox\\", "\\overwatch\\"];
const NOT_GAMES: &[&str] = &["epicgameslauncher", "riotclientservices", "riotclientux", "riot client", "steam", "battle.net", "eadesktop", "ubisoftconnect", "upc", "wallpaper64", "wallpaper32", "obs64", "launcher", "rockstarservice", "socialclubhelper", "galaxyclient", "voicemeeter"];

pub fn channel(exe: &str, path: &str) -> &'static str {
    let e = exe.to_lowercase();
    let e = e.strip_suffix(".exe").unwrap_or(&e);
    let p = path.to_lowercase();
    if CHAT.contains(&e) {
        return "chat";
    }
    if MEDIA.contains(&e) {
        return "media";
    }
    if NOT_GAMES.contains(&e) {
        return "aux";
    }
    if GAME.contains(&e) || e.ends_with("-win64-shipping") || e.ends_with("-wingdk-shipping") || GAME_DIRS.iter().any(|d| p.contains(d)) {
        return "game";
    }
    "aux"
}

#[cfg(test)]
mod tests {
    use super::channel;
    #[test]
    fn guesses() {
        assert_eq!(channel("Discord.exe", r"C:\Users\x\AppData\Local\Discord\app-1\Discord.exe"), "chat");
        assert_eq!(channel("chrome.exe", ""), "media");
        assert_eq!(channel("PalWorld-Win64-Shipping.exe", r"D:\x\PalWorld-Win64-Shipping.exe"), "game");
        assert_eq!(channel("hades2.exe", r"D:\SteamLibrary\steamapps\common\Hades II\hades2.exe"), "game");
        assert_eq!(channel("wallpaper64.exe", r"D:\SteamLibrary\steamapps\common\wallpaper_engine\wallpaper64.exe"), "aux");
        assert_eq!(channel("#system", ""), "aux");
        assert_eq!(channel("notepad.exe", r"C:\Windows\notepad.exe"), "aux");
    }
}
