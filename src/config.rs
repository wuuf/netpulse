//! Einstellungen als JSON-Datei im Benutzerverzeichnis.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::{env, fs, io};

pub const INTERVALS_MS: [u64; 4] = [500, 1000, 2000, 5000];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Bytes,
    Bits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decimals {
    Auto,
    Zero,
    One,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextColor {
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub interval_ms: u64,
    pub unit: Unit,
    pub decimals: Decimals,
    /// Kennung der Schnittstelle; `None` summiert alle physischen Adapter.
    pub adapter: Option<String>,
    pub show_symbols: bool,
    pub two_lines: bool,
    pub text_color: TextColor,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            interval_ms: 1000,
            unit: Unit::Bytes,
            decimals: Decimals::Auto,
            adapter: None,
            show_symbols: true,
            two_lines: true,
            text_color: TextColor::System,
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        #[cfg(windows)]
        let base = PathBuf::from(env::var_os("APPDATA")?);
        #[cfg(not(windows))]
        let base = PathBuf::from(env::var_os("HOME")?).join("Library/Application Support");
        Some(base.join("NetPulse").join("config.json"))
    }

    pub fn load() -> Self {
        Self::path()
            .map(|p| Self::load_from(&p))
            .unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "kein Benutzerverzeichnis"))?;
        self.save_to(&path)
    }

    fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(mut config) => {
                if !INTERVALS_MS.contains(&config.interval_ms) {
                    config.interval_ms = Self::default().interval_ms;
                }
                config
            }
            Err(_) => {
                // Defekte Datei aufheben, statt sie beim nächsten Speichern zu überschreiben.
                let _ = fs::rename(path, path.with_extension("json.bak"));
                Self::default()
            }
        }
    }

    fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, serde_json::to_string_pretty(self)?)?;
        fs::rename(&temp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("netpulse-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir.join("config.json")
    }

    #[test]
    fn round_trip() {
        let path = temp_file("roundtrip");
        let config = Config {
            interval_ms: 5000,
            unit: Unit::Bits,
            adapter: Some("en0".into()),
            ..Config::default()
        };
        config.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path), config);
    }

    #[test]
    fn missing_fields_and_bad_interval_use_defaults() {
        let path = temp_file("partial");
        fs::write(&path, r#"{"interval_ms": 1, "two_lines": false}"#).unwrap();
        let config = Config::load_from(&path);
        assert_eq!(config.interval_ms, 1000);
        assert!(!config.two_lines);
        assert_eq!(config.unit, Unit::Bytes);
    }

    #[test]
    fn broken_file_is_kept_as_backup() {
        let path = temp_file("broken");
        fs::write(&path, "{kaputt").unwrap();
        assert_eq!(Config::load_from(&path), Config::default());
        assert_eq!(
            fs::read_to_string(path.with_extension("json.bak")).unwrap(),
            "{kaputt"
        );
    }
}
