use crate::theme::{FontPreset, ThemeKind};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VizMode {
    #[serde(alias = "Orbit")]
    Patch,
    Circuit,
    Timeline,
    Console,
}

impl VizMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Patch => "01 PATCH",
            Self::Circuit => "02 CIRCUIT",
            Self::Timeline => "03 TIMELINE",
            Self::Console => "04 CONSOLE",
        }
    }

    pub fn cutout(&self) -> &'static str {
        match self {
            Self::Patch => "PATCH",
            Self::Circuit => "CIRCUIT",
            Self::Timeline => "TIMELINE",
            Self::Console => "CONSOLE",
        }
    }

    pub fn all() -> &'static [VizMode] {
        &[Self::Patch, Self::Circuit, Self::Timeline, Self::Console]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefreshInterval {
    Sec1,
    Sec2,
    Sec5,
    Manual,
}

impl RefreshInterval {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Sec1 => "1S",
            Self::Sec2 => "2S",
            Self::Sec5 => "5S",
            Self::Manual => "MANUAL",
        }
    }

    pub fn status_label(&self) -> &'static str {
        match self {
            Self::Sec1 => "LIVE 1S",
            Self::Sec2 => "LIVE 2S",
            Self::Sec5 => "LIVE 5S",
            Self::Manual => "MANUAL",
        }
    }

    pub fn duration(&self) -> Option<Duration> {
        match self {
            Self::Sec1 => Some(Duration::from_secs(1)),
            Self::Sec2 => Some(Duration::from_secs(2)),
            Self::Sec5 => Some(Duration::from_secs(5)),
            Self::Manual => None,
        }
    }

    pub fn all() -> &'static [RefreshInterval] {
        &[Self::Sec1, Self::Sec2, Self::Sec5, Self::Manual]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub dark_mode: bool,
    pub font_index: usize, // 0: IBM Plex, 1: Space Mono, 2: JetBrains
    pub viz_mode: VizMode,
    pub refresh_interval: RefreshInterval,
    pub privacy_mask: bool,
    pub show_ipv6: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dark_mode: true,
            font_index: 0,
            viz_mode: VizMode::Patch,
            refresh_interval: RefreshInterval::Sec2,
            privacy_mask: false,
            show_ipv6: true,
        }
    }
}

impl AppSettings {
    pub fn theme_kind(&self) -> ThemeKind {
        if self.dark_mode {
            ThemeKind::Noir
        } else {
            ThemeKind::Paper
        }
    }

    pub fn font_preset(&self) -> FontPreset {
        match self.font_index {
            1 => FontPreset::SpaceMono,
            2 => FontPreset::JetBrains,
            _ => FontPreset::IbmPlex,
        }
    }

    pub fn set_font_preset(&mut self, fp: FontPreset) {
        self.font_index = match fp {
            FontPreset::IbmPlex => 0,
            FontPreset::SpaceMono => 1,
            FontPreset::JetBrains => 2,
        };
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortWatchEntry {
    pub port: u16,
    pub label: String,
    #[serde(default)]
    pub note: String,
}

impl PortWatchEntry {
    pub fn new(port: u16, label: impl Into<String>) -> Self {
        Self {
            port,
            label: label.into(),
            note: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedStore {
    pub settings: AppSettings,
    pub watchlist: Vec<PortWatchEntry>,
}

impl Default for PersistedStore {
    fn default() -> Self {
        Self {
            settings: AppSettings::default(),
            watchlist: vec![
                PortWatchEntry::new(3000, "NODE / NEXT"),
                PortWatchEntry::new(5173, "VITE DEV"),
                PortWatchEntry::new(5432, "POSTGRES"),
                PortWatchEntry::new(8080, "HTTP ALT"),
            ],
        }
    }
}

impl PersistedStore {
    /// Persists state to `%APPDATA%\portscope\state.json`.
    pub fn storage_path() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("portscope").join("state.json")
    }

    pub fn load() -> Self {
        let path = Self::storage_path();
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(parsed) = serde_json::from_str::<Self>(&text) {
                return parsed;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::storage_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(&path, json);
        }
    }

    pub fn add_watch(&mut self, port: u16, label: String) -> bool {
        if self.watchlist.iter().any(|w| w.port == port) {
            return false;
        }
        self.watchlist.push(PortWatchEntry::new(port, label));
        self.watchlist.sort_by_key(|w| w.port);
        self.save();
        true
    }

    pub fn remove_watch(&mut self, port: u16) {
        let before = self.watchlist.len();
        self.watchlist.retain(|w| w.port != port);
        if self.watchlist.len() != before {
            self.save();
        }
    }

    pub fn is_watched(&self, port: u16) -> bool {
        self.watchlist.iter().any(|w| w.port == port)
    }
}
