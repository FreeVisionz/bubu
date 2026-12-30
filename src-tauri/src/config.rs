use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBinding {
    pub code: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub local_volume: u8,
    pub remote_volume: u8,
    pub allow_overlap: bool,
    pub allow_multiple_output_apps: bool,
    /// Theme family: default, ios, cyberpunk, catppuccin, gruvbox,
    /// windows10 or windows11. Light/dark is stored separately in `mode`.
    pub theme: String,
    /// "dark" or "light", applied to whichever theme family is selected.
    pub mode: String,
    pub stop_hotkey: Option<KeyBinding>,
    pub minimize_to_tray: bool,
    pub hardware_acceleration: bool,
    pub debug_export: bool,
    pub mic_passthrough: bool,
    pub backend: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            local_volume: 60,
            remote_volume: 100,
            allow_overlap: false,
            allow_multiple_output_apps: true,
            theme: "default".into(),
            mode: "dark".into(),
            stop_hotkey: None,
            minimize_to_tray: false,
            hardware_acceleration: true,
            debug_export: false,
            mic_passthrough: true,
            backend: "auto".into(),
        }
    }
}

impl Settings {
    pub fn normalize(&mut self) {
        self.normalize_for_environment(crate::backend::running_in_flatpak());
    }

    fn normalize_for_environment(&mut self, flatpak: bool) {
        self.local_volume = self.local_volume.min(100);
        self.remote_volume = self.remote_volume.min(100);
        // Migrate configs written before light/dark became a separate `mode`:
        // they stored dark/light in `theme`.
        if self.theme == "dark" || self.theme == "light" {
            self.mode = std::mem::take(&mut self.theme);
        }
        if !matches!(
            self.theme.as_str(),
            "default" | "ios" | "cyberpunk" | "catppuccin" | "gruvbox" | "windows10" | "windows11"
        ) {
            self.theme = "default".into();
        }
        if !matches!(self.mode.as_str(), "dark" | "light") {
            self.mode = "dark".into();
        }
        if !matches!(self.backend.as_str(), "auto" | "pipewire" | "pulseaudio") {
            self.backend = "auto".into();
        }
        // Flatpak has no narrow PipeWire socket permission; migrate any saved
        // native PipeWire choice to Auto (which uses the PulseAudio socket).
        if flatpak && self.backend == "pipewire" {
            self.backend = "auto".into();
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSound {
    pub id: String,
    pub name: String,
    /// Cached duration so the UI can show it without decoding the clip into RAM.
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub hotkey: Option<KeyBinding>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub sounds: Vec<SavedSound>,
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
        .join("bubu")
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"))
        .join("bubu")
}

pub fn library_dir() -> PathBuf {
    data_dir().join("library")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn load_config(path: &Path) -> Config {
    let mut config = read_config_text(path)
        .and_then(|text| serde_json::from_str::<Config>(&text).ok())
        .unwrap_or_default();
    config.settings.normalize();
    config
}

/// Read only a bounded regular file. `O_NOFOLLOW` + the metadata check prevent
/// a symlink/FIFO/oversized file from hanging or exhausting memory at startup.
fn read_config_text(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_CONFIG_BYTES {
        return None;
    }
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    let file = opts.open(path).ok()?;
    let mut text = String::new();
    (&file)
        .take(MAX_CONFIG_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= MAX_CONFIG_BYTES).then_some(text)
}

/// Write config atomically (unique same-dir temp file + rename) so a crash
/// never leaves a truncated config. `create_new` refuses symlink attacks; the
/// temp file is mode 0600 and the previous file is replaced only on success.
pub fn save_config(path: &Path, config: &Config) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create config dir: {e}"))?;
    }
    let json =
        serde_json::to_string_pretty(config).map_err(|e| format!("serialize config: {e}"))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = path.with_file_name(format!(
        ".{}.tmp-{}-{nanos}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.json"),
        std::process::id()
    ));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("create config temp: {e}"))?;
    let write_result = file
        .write_all(json.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(format!("write config: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("replace config: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_clamps_and_fixes_invalid_values() {
        let mut s = Settings {
            local_volume: 250,
            remote_volume: 200,
            theme: "neon".into(),
            backend: "jack".into(),
            ..Settings::default()
        };
        s.normalize();
        assert_eq!(s.local_volume, 100);
        assert_eq!(s.remote_volume, 100);
        assert_eq!(s.theme, "default");
        assert_eq!(s.mode, "dark");
        assert_eq!(s.backend, "auto");
        for theme in [
            "default",
            "ios",
            "cyberpunk",
            "catppuccin",
            "gruvbox",
            "windows10",
            "windows11",
        ] {
            for mode in ["dark", "light"] {
                s.theme = theme.into();
                s.mode = mode.into();
                s.normalize();
                assert_eq!(s.theme, theme);
                assert_eq!(s.mode, mode);
            }
        }
    }

    #[test]
    fn flatpak_normalizes_native_pipewire_preference_to_auto() {
        let mut flatpak = Settings {
            backend: "pipewire".into(),
            ..Settings::default()
        };
        flatpak.normalize_for_environment(true);
        assert_eq!(flatpak.backend, "auto");
        let mut host = Settings {
            backend: "pipewire".into(),
            ..Settings::default()
        };
        host.normalize_for_environment(false);
        assert_eq!(host.backend, "pipewire");
    }

    #[test]
    fn legacy_theme_values_migrate_to_default_family_plus_mode() {
        let mut s = Settings {
            theme: "light".into(),
            ..Settings::default()
        };
        s.normalize();
        assert_eq!(s.theme, "default");
        assert_eq!(s.mode, "light");
        let mut s = Settings {
            theme: "dark".into(),
            ..Settings::default()
        };
        s.normalize();
        assert_eq!(s.theme, "default");
        assert_eq!(s.mode, "dark");
    }

    #[cfg(unix)]
    #[test]
    fn load_config_rejects_symlink_and_oversized_files() {
        let dir = std::env::temp_dir().join(format!("bubu-config-safe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let target = dir.join("target.json");
        fs::write(&target, r#"{"settings":{"local_volume":7}}"#).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let cfg = load_config(&path);
        assert_eq!(cfg.settings.local_volume, Settings::default().local_volume);
        fs::remove_file(&path).unwrap();
        fs::write(&path, vec![b' '; (MAX_CONFIG_BYTES + 1) as usize]).unwrap();
        let cfg = load_config(&path);
        assert_eq!(cfg.settings.local_volume, Settings::default().local_volume);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_roundtrip_and_partial_json() {
        let dir = std::env::temp_dir().join(format!("bubu-config-test-{}", std::process::id()));
        let path = dir.join("config.json");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            &path,
            r#"{"settings":{"local_volume":33},"sounds":[{"id":"a.mp3","name":"A"}]}"#,
        )
        .unwrap();
        let mut cfg = load_config(&path);
        assert_eq!(cfg.settings.local_volume, 33);
        assert_eq!(cfg.settings.remote_volume, 100);
        assert_eq!(cfg.settings.theme, "default");
        assert_eq!(cfg.settings.mode, "dark");
        assert_eq!(cfg.sounds.len(), 1);
        assert_eq!(cfg.sounds[0].duration_ms, 0);
        cfg.settings.stop_hotkey = Some(KeyBinding {
            code: "Escape".into(),
            label: "Esc".into(),
        });
        save_config(&path, &cfg).unwrap();
        let reloaded = load_config(&path);
        assert_eq!(reloaded.settings.stop_hotkey.unwrap().code, "Escape");
        let _ = fs::remove_dir_all(&dir);
    }
}
