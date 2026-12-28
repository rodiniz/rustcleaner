use egui_lucide::Lucide;

#[derive(Clone, Debug)]
pub struct StartupEntry {
    pub name: String,
    pub command: String,
    pub location: String,
}

impl StartupEntry {
    pub fn icon(&self) -> Lucide {
        let name = self.name.to_lowercase();
        let command = self.command.to_lowercase();
        let combined = format!("{name} {command}");

        if combined.contains("chrome")
            || combined.contains("firefox")
            || combined.contains("edge")
            || combined.contains("brave")
            || combined.contains("opera")
            || combined.contains("safari")
        {
            return Lucide::Globe;
        }
        if combined.contains("spotify")
            || combined.contains("itunes")
            || combined.contains("music")
            || combined.contains("audacious")
            || combined.contains("rhythmbox")
        {
            return Lucide::Headphones;
        }
        if combined.contains("discord")
            || combined.contains("slack")
            || combined.contains("teams")
            || combined.contains("skype")
            || combined.contains("zoom")
            || combined.contains("telegram")
            || combined.contains("whatsapp")
        {
            return Lucide::Users;
        }
        if combined.contains("steam")
            || combined.contains("epic")
            || combined.contains("origin")
            || combined.contains("uplay")
            || combined.contains("gog")
            || combined.contains("battle")
        {
            return Lucide::Gamepad2;
        }
        if combined.contains("notion")
            || combined.contains("obsidian")
            || combined.contains("evernote")
            || combined.contains("onenote")
        {
            return Lucide::BookOpen;
        }
        if combined.contains("dropbox")
            || combined.contains("onedrive")
            || combined.contains("googledrive")
            || combined.contains("box")
            || combined.contains("megasync")
        {
            return Lucide::Cloud;
        }
        if combined.contains("google") || combined.contains("bing") || combined.contains("yahoo") {
            return Lucide::Globe;
        }
        if combined.contains("adobe")
            || combined.contains("office")
            || combined.contains("word")
            || combined.contains("excel")
            || combined.contains("powerpoint")
            || combined.contains("pdf")
            || combined.contains("acrobat")
            || combined.contains("reader")
        {
            return Lucide::FileText;
        }
        if combined.contains("nvidia")
            || combined.contains("amd")
            || combined.contains("intel")
            || combined.contains("driver")
            || combined.contains("gpu")
            || combined.contains("graphics")
            || combined.contains("radeon")
            || combined.contains("geforce")
        {
            return Lucide::HardDrive;
        }
        if combined.contains("update")
            || combined.contains("updater")
            || combined.contains("update notifier")
        {
            return Lucide::RefreshCw;
        }
        if combined.contains("security")
            || combined.contains("antivirus")
            || combined.contains("defender")
            || combined.contains("mcafee")
            || combined.contains("norton")
            || combined.contains("avast")
            || combined.contains("kaspersky")
            || combined.contains("bitdefender")
            || combined.contains("malware")
        {
            return Lucide::Shield;
        }
        if combined.contains("python")
            || combined.contains("java")
            || combined.contains("node")
            || combined.contains("npm")
            || combined.contains("ruby")
            || combined.contains("php")
        {
            return Lucide::Languages;
        }
        if combined.contains("docker")
            || combined.contains("kubernetes")
            || combined.contains("kube")
            || combined.contains("container")
        {
            return Lucide::GitBranch;
        }
        if combined.contains("git") {
            return Lucide::GitBranch;
        }
        if combined.contains("vscode")
            || combined.contains("visual studio")
            || combined.contains("sublime")
            || combined.contains("atom")
            || combined.contains("notepad")
            || combined.contains("editor")
        {
            return Lucide::Code;
        }
        if combined.contains("audio")
            || combined.contains("sound")
            || combined.contains("realtek")
            || combined.contains("microphone")
            || combined.contains("speaker")
        {
            return Lucide::Volume2;
        }
        if combined.contains("network")
            || combined.contains("wifi")
            || combined.contains("wireless")
            || combined.contains("ethernet")
        {
            return Lucide::Wifi;
        }
        if combined.contains("bluetooth") {
            return Lucide::Bluetooth;
        }
        if combined.contains("mouse")
            || combined.contains("keyboard")
            || combined.contains("razer")
            || combined.contains("logitech")
            || combined.contains("corsair")
        {
            return Lucide::Mouse;
        }
        if combined.contains("media")
            || combined.contains("vlc")
            || combined.contains("player")
            || combined.contains("potplayer")
            || combined.contains("kmplayer")
        {
            return Lucide::Play;
        }
        if combined.contains("cloud")
            || combined.contains("backup")
            || combined.contains("sync")
            || combined.contains("resilio")
            || combined.contains("syncthing")
        {
            return Lucide::Cloud;
        }

        Lucide::AppWindow
    }
}

#[cfg(windows)]
pub fn read_startup_entries() -> Result<Vec<StartupEntry>, String> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER, enums::HKEY_LOCAL_MACHINE};

    let locations = [
        (RegKey::predef(HKEY_CURRENT_USER), "HKCU Run"),
        (RegKey::predef(HKEY_LOCAL_MACHINE), "HKLM Run"),
    ];
    let subkey = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    let mut entries = Vec::new();

    for (hive, label) in locations {
        let Ok(key) = hive.open_subkey(subkey) else {
            continue;
        };
        for (name, _) in key.enum_values().flatten() {
            let command = key
                .get_value::<String, _>(&name)
                .unwrap_or_else(|_| "(unable to read command)".to_owned());
            entries.push(StartupEntry {
                name,
                command,
                location: label.to_owned(),
            });
        }
    }

    entries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(entries)
}

#[cfg(windows)]
pub fn remove_startup_entry(name: &str, location: &str) -> Result<(), String> {
    let hive = if location == "HKCU Run" {
        winreg::enums::HKEY_CURRENT_USER
    } else if location == "HKLM Run" {
        winreg::enums::HKEY_LOCAL_MACHINE
    } else {
        return Err(format!("Unknown startup location: {location}"));
    };

    let subkey = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    let key = winreg::RegKey::predef(hive)
        .open_subkey_with_flags(subkey, winreg::enums::KEY_SET_VALUE)
        .map_err(|error| format!("Failed to open Run key: {error}"))?;

    key.delete_value(name)
        .map_err(|error| format!("Failed to remove startup entry '{name}': {error}"))?;

    Ok(())
}

#[cfg(not(windows))]
pub fn read_startup_entries() -> Result<Vec<StartupEntry>, String> {
    Err("Startup inventory is currently available only on Windows.".to_owned())
}

#[cfg(not(windows))]
pub fn remove_startup_entry(_name: &str, _location: &str) -> Result<(), String> {
    Err("Startup inventory is currently available only on Windows.".to_owned())
}
