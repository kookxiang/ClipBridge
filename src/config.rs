use std::{fmt, fs, path::PathBuf};

use anyhow::Result;
use serde::{de::Error as _, Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncryptionMode {
    Off,
    Enforce,
}

impl Serialize for EncryptionMode {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(match self {
            Self::Off => "off",
            Self::Enforce => "enforce",
        })
    }
}

impl<'de> Deserialize<'de> for EncryptionMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "off" => Ok(Self::Off),
            "enforce" | "setup" => Ok(Self::Enforce),
            other => Err(D::Error::custom(format!("invalid encryption mode: {other}"))),
        }
    }
}

impl Default for EncryptionMode {
    fn default() -> Self {
        Self::Off
    }
}

impl fmt::Display for EncryptionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self {
            Self::Off => "off",
            Self::Enforce => "enforce",
        };
        f.write_str(value)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub device_name: String,
    pub listen_addr: String,
    pub mdns_enabled: bool,
    pub clipboard_poll_interval_ms: u64,
    pub conflict_window_ms: u64,
    pub suppress_window_ms: u64,
    #[serde(default)]
    pub encryption: EncryptionMode,
}

pub const DEFAULT_MAX_CLIPBOARD_BYTES: usize = 128 * 1024 * 1024;

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            device_name: default_device_name(),
            listen_addr: "0.0.0.0:34873".to_string(),
            mdns_enabled: true,
            clipboard_poll_interval_ms: 1000,
            conflict_window_ms: 3000,
            suppress_window_ms: 1000,
            encryption: EncryptionMode::Off,
        }
    }
}

impl AppConfig {
    pub fn load_or_create() -> Result<Self> {
        let path = config_path()?;
        if path.exists() {
            let raw = fs::read_to_string(path)?;
            let mut cfg: Self = toml::from_str(&raw)?;
            cfg.device_name = resolved_device_name(Some(&cfg.device_name));
            return Ok(cfg);
        }

        let cfg = Self::default();
        cfg.save()?;
        Ok(cfg)
    }

    pub fn save(&self) -> Result<()> {
        let path = config_path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }
}

pub fn data_dir() -> Result<PathBuf> {
    if let Ok(path) = std::env::var("CLIPBRIDGE_DATA_DIR") {
        return Ok(PathBuf::from(path));
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            let path = PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("ClipBridge");
            fs::create_dir_all(&path)?;
            return Ok(path);
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(local_appdata) = std::env::var("LOCALAPPDATA") {
            let path = PathBuf::from(local_appdata).join("ClipBridge");
            fs::create_dir_all(&path)?;
            return Ok(path);
        }
    }

    let fallback = std::env::current_dir()?.join(".clipbridge");
    fs::create_dir_all(&fallback)?;
    Ok(fallback)
}

pub fn log_dir() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .map_err(|_| anyhow::anyhow!("unable to determine HOME for log directory"))?;
        let path = home.join("Library").join("Logs").join("ClipBridge");
        fs::create_dir_all(&path)?;
        return Ok(path);
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(local_appdata) = std::env::var("LOCALAPPDATA") {
            let path = PathBuf::from(local_appdata).join("ClipBridge").join("Logs");
            fs::create_dir_all(&path)?;
            return Ok(path);
        }

        let path = data_dir()?.join("Logs");
        fs::create_dir_all(&path)?;
        return Ok(path);
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let path = data_dir()?.join("logs");
        fs::create_dir_all(&path)?;
        return Ok(path);
    }
}

pub fn config_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("config.toml"))
}

pub fn identity_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("identity.json"))
}

pub fn peers_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("peers.json"))
}

pub fn trusted_peers_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("trusted_peers.json"))
}

fn default_device_name() -> String {
    resolved_device_name(None)
}

fn resolved_device_name(configured: Option<&str>) -> String {
    if let Ok(name) = hostname::get() {
        let name = name.to_string_lossy().trim().to_string();
        if !name.is_empty() {
            return name;
        }
    }

    for env_key in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(name) = std::env::var(env_key) {
            let name = name.trim().to_string();
            if !name.is_empty() {
                return name;
            }
        }
    }

    configured
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| "unknown-device".to_string())
}

pub fn local_capabilities_bits() -> u8 {
    0
}
