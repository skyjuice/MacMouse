use crate::model::{AppConfig, DeviceProfile};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Manages reading and atomic writing of MacMouse settings on disk.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    /// Default macOS Application Support location:
    /// `~/Library/Application Support/MacMouse/settings.json`
    pub fn default_location() -> Self {
        let base = dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("MacMouse");
        Self {
            path: base.join("settings.json"),
        }
    }

    pub fn with_path(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads persisted configuration, falling back gracefully to defaults if missing or corrupt.
    pub fn load(&self) -> AppConfig {
        match fs::read_to_string(&self.path) {
            Ok(contents) => serde_json::from_str::<AppConfig>(&contents).unwrap_or_default(),
            Err(_) => AppConfig::default(),
        }
    }

    /// Atomically persists configuration by writing to a sibling temporary file and renaming.
    pub fn save(&self, config: &AppConfig) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(config)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let tmp_path = self.path.with_extension("json.tmp");
        fs::write(&tmp_path, json)?;
        fs::rename(&tmp_path, &self.path)?;
        Ok(())
    }

    /// Returns a mutable reference to the profile for `stable_id`, creating one if absent.
    pub fn ensure_device_profile<'a>(
        config: &'a mut AppConfig,
        stable_id: &str,
        device_name: &str,
    ) -> &'a mut DeviceProfile {
        let profile = config
            .devices
            .entry(stable_id.to_string())
            .or_insert_with(|| DeviceProfile {
                device_name: device_name.to_string(),
                ..DeviceProfile::default()
            });
        if !device_name.is_empty() {
            profile.device_name = device_name.to_string();
        }
        profile
    }
}
