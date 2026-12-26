use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::i18n::{self, Language};
use crate::memory::cleaner::{CleanOptions, CleanReport};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    pub language: Language,
    pub clean_options: CleanOptions,
    pub auto_clean_threshold_enabled: bool,
    pub auto_clean_threshold_percent: u8,
    pub auto_clean_cooldown_secs: u64,
    pub auto_clean_interval_enabled: bool,
    pub auto_clean_interval_mins: u64,
    pub clean_on_startup: bool,
    pub minimize_to_tray_on_close: bool,
    pub start_minimized: bool,
    pub refresh_interval_ms: u64,
    pub dark_mode: bool,
    pub exclusions: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: 3,
            language: Language::Vi,
            clean_options: CleanOptions::default(),
            auto_clean_threshold_enabled: false,
            auto_clean_threshold_percent: 80,
            auto_clean_cooldown_secs: 60,
            auto_clean_interval_enabled: false,
            auto_clean_interval_mins: 30,
            clean_on_startup: false,
            minimize_to_tray_on_close: true,
            start_minimized: false,
            refresh_interval_ms: 1000,
            dark_mode: false, 
            exclusions: default_exclusions(),
        }
    }
}

pub fn default_exclusions() -> Vec<String> {
    vec![
        "System".to_string(),
        "Registry".to_string(),
        "Memory Compression".to_string(),
        "smss.exe".to_string(),
        "csrss.exe".to_string(),
        "wininit.exe".to_string(),
        "services.exe".to_string(),
        "lsass.exe".to_string(),
        "dwm.exe".to_string(),
        "MsMpEng.exe".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanHistoryEntry {
    pub timestamp: String,
    pub trigger: String,
    pub used_before_bytes: u64,
    pub used_after_bytes: u64,
    pub percent_before: f32,
    pub percent_after: f32,
    pub freed_bytes: i64,
    pub standby_freed_bytes: Option<i64>,
    pub processes_trimmed: usize,
    pub duration_ms: u64,
    pub is_admin: bool,
}

impl From<&CleanReport> for CleanHistoryEntry {
    fn from(r: &CleanReport) -> Self {
        Self {
            timestamp: r.timestamp.clone(),
            trigger: r.trigger.clone(),
            used_before_bytes: r.before.physical_used,
            used_after_bytes: r.after.physical_used,
            percent_before: r.before.physical_percent,
            percent_after: r.after.physical_percent,
            freed_bytes: r.physical_freed_bytes,
            standby_freed_bytes: r.standby_freed_bytes,
            processes_trimmed: r.processes_trimmed,
            duration_ms: r.duration_ms,
            is_admin: r.is_admin,
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            if parent.join("config.json").exists() {
                return parent.to_path_buf();
            }
        }
    }

    if let Some(appdata) = std::env::var_os("APPDATA") {
        let dir = PathBuf::from(&appdata).join("ferram");
        let legacy = PathBuf::from(&appdata).join("ram-optimizer");
        if !dir.exists() && legacy.exists() {
            let _ = fs::create_dir_all(&dir);
            for file in ["config.json", "history.json"] {
                let src = legacy.join(file);
                if src.exists() {
                    let _ = fs::copy(&src, dir.join(file));
                }
            }
        } else {
            let _ = fs::create_dir_all(&dir);
        }
        return dir;
    }

    PathBuf::from(".")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn history_path() -> PathBuf {
    config_dir().join("history.json")
}

impl AppConfig {
    pub fn load() -> Self {
        let path = config_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&raw) {
                if cfg.schema_version < 3 {
                    cfg.schema_version = 3;
                    cfg.dark_mode = false;
                    let _ = cfg.save();
                }
                cfg.auto_clean_threshold_percent = cfg.auto_clean_threshold_percent.clamp(30, 98);
                cfg.auto_clean_cooldown_secs = cfg.auto_clean_cooldown_secs.clamp(10, 3600);
                cfg.auto_clean_interval_mins = cfg.auto_clean_interval_mins.clamp(1, 1440);
                cfg.refresh_interval_ms = cfg.refresh_interval_ms.clamp(250, 10_000);
                i18n::set_active_language(cfg.language);
                return cfg;
            }
        }
        let def = Self::default();
        i18n::set_active_language(def.language);
        def
    }

    pub fn save(&self) -> Result<(), String> {
        let s = i18n::current();
        let path = config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", s.err_config_dir))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("{}: {e}", s.err_config_serialize))?;
        fs::write(&path, json).map_err(|e| format!("{}: {e}", s.err_config_save))
    }

    pub fn add_exclusion(&mut self, name: &str) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return false;
        }
        if self
            .exclusions
            .iter()
            .any(|e| e.eq_ignore_ascii_case(trimmed))
        {
            return false;
        }
        self.exclusions.push(trimmed.to_string());
        true
    }

    pub fn remove_exclusion(&mut self, name: &str) -> bool {
        let before = self.exclusions.len();
        self.exclusions.retain(|e| !e.eq_ignore_ascii_case(name.trim()));
        self.exclusions.len() != before
    }
}

pub fn load_history() -> Vec<CleanHistoryEntry> {
    let path = history_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(entries) = serde_json::from_str::<Vec<CleanHistoryEntry>>(&raw) {
            return entries;
        }
    }
    Vec::new()
}

pub fn append_history(entry: CleanHistoryEntry) -> Vec<CleanHistoryEntry> {
    let mut entries = load_history();
    entries.insert(0, entry);
    entries.truncate(100);
    let path = history_path();
    if let Ok(json) = serde_json::to_string_pretty(&entries) {
        let _ = fs::write(path, json);
    }
    entries
}

pub fn clear_history() {
    let path = history_path();
    let _ = fs::write(path, "[]");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_exclusions_case_insensitive() {
        let mut cfg = AppConfig::default();
        assert!(cfg.add_exclusion("MyApp.exe"));
        assert!(!cfg.add_exclusion("myapp.exe"));
        assert!(cfg.remove_exclusion("MYAPP.EXE"));
        assert!(!cfg.remove_exclusion("myapp.exe"));
    }
}
