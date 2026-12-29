use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use serde::{Deserialize, Deserializer, Serialize};

use crate::i18n::{self, Language};
use crate::memory::cleaner::{CleanOptions, CleanReport};

pub const THRESHOLD_MIN: u8 = 40;
pub const THRESHOLD_MAX: u8 = 95;
pub const COOLDOWN_MIN_SECS: u64 = 15;
pub const COOLDOWN_MAX_SECS: u64 = 600;
pub const INTERVAL_MIN_MINS: u64 = 5;
pub const INTERVAL_MAX_MINS: u64 = 240;
pub const REFRESH_MIN_MS: u64 = 500;
pub const REFRESH_MAX_MS: u64 = 5_000;

const KNOWN_EXTENSIONLESS_PROCS: &[&str] = &[
    "system",
    "idle",
    "registry",
    "memory compression",
    "secure system",
    "vmmem",
    "vmmemwsl",
    "vmmemcmzygote",
];

static CONFIG_CORRUPT_WARNING: AtomicBool = AtomicBool::new(false);
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn take_config_corrupt_warning() -> bool {
    CONFIG_CORRUPT_WARNING.swap(false, Ordering::Relaxed)
}

fn deserialize_language<'de, D>(deserializer: D) -> Result<Language, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<serde_json::Value>::deserialize(deserializer)?;
    if let Some(val) = opt {
        if let Ok(lang) = serde_json::from_value::<Language>(val) {
            return Ok(lang);
        }
    }
    Ok(Language::default())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    #[serde(deserialize_with = "deserialize_language")]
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
            schema_version: 5,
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
        "audiodg.exe".to_string(),
        "vmmem".to_string(),
        "vmmemWSL".to_string(),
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

pub fn normalize_process_name(name: &str) -> String {
    let trimmed = name.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let base = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim();
    if base.is_empty() {
        return String::new();
    }
    let lower = base.to_lowercase();
    if !base.contains('.') && !KNOWN_EXTENSIONLESS_PROCS.contains(&lower.as_str()) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

pub fn is_process_excluded(proc_name: &str, excluded_lower: &HashSet<String>) -> bool {
    let lower = proc_name.to_lowercase();
    if excluded_lower.contains(&lower) {
        return true;
    }
    if let Some(stem) = lower.strip_suffix(".exe") {
        if !KNOWN_EXTENSIONLESS_PROCS.contains(&stem) && excluded_lower.contains(stem) {
            return true;
        }
    }
    false
}

pub fn atomic_write(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("data.json");
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{}.{}.{}.tmp", file_name, std::process::id(), seq));

    {
        let mut file = File::create(&tmp_path)?;
        file.write_all(contents)?;
        file.sync_all()?;
    }

    let mut last_err = None;
    for attempt in 0..3 {
        match fs::rename(&tmp_path, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
        }
    }

    let _ = fs::remove_file(&tmp_path);
    Err(last_err.unwrap_or_else(|| std::io::Error::other("atomic rename failed")))
}

fn with_history_lock<T>(on_locked: impl FnOnce() -> T, on_failed: impl FnOnce() -> T) -> T {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            LockFileEx, UnlockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
        };
        use windows_sys::Win32::System::IO::OVERLAPPED;

        let lock_path = config_dir().join(".history.lock");
        if let Some(parent) = lock_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let Ok(lock_file) = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
        else {
            return on_failed();
        };

        let handle = lock_file.as_raw_handle();
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        let mut acquired = false;
        for attempt in 0..60 {
            let ok = unsafe {
                LockFileEx(
                    handle,
                    LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                    0,
                    1,
                    0,
                    &mut overlapped,
                )
            };
            if ok != 0 {
                acquired = true;
                break;
            }
            if attempt < 59 {
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        }

        if !acquired {
            return on_failed();
        }

        struct UnlockGuard {
            handle: *mut std::ffi::c_void,
        }
        impl Drop for UnlockGuard {
            fn drop(&mut self) {
                unsafe {
                    let mut ov: OVERLAPPED = std::mem::zeroed();
                    let _ = UnlockFileEx(self.handle, 0, 1, 0, &mut ov);
                }
            }
        }
        let _guard = UnlockGuard { handle };
        on_locked()
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = on_failed;
        on_locked()
    }
}

impl AppConfig {
    pub fn load() -> Self {
        let path = config_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if !raw.trim().is_empty() {
                match serde_json::from_str::<AppConfig>(&raw) {
                    Ok(mut cfg) => {
                        let mut migrated = false;
                        if cfg.schema_version < 3 {
                            cfg.dark_mode = false;
                            migrated = true;
                        }
                        if cfg.schema_version < 4 {
                            let o = &cfg.clean_options;
                            let was_legacy_balanced = o.working_sets
                                && o.system_file_cache
                                && !o.modified_page_list
                                && o.standby_list
                                && !o.standby_list_low_priority
                                && o.combine_memory_lists
                                && o.registry_cache
                                && o.kernel_working_set_purge;
                            if was_legacy_balanced {
                                cfg.clean_options.kernel_working_set_purge = false;
                            }
                            cfg.schema_version = 4;
                            migrated = true;
                        }
                        if cfg.schema_version < 5 {
                            let o = &cfg.clean_options;
                            let was_v4_balanced = o.working_sets
                                && o.system_file_cache
                                && !o.modified_page_list
                                && o.standby_list
                                && !o.standby_list_low_priority
                                && o.combine_memory_lists
                                && o.registry_cache
                                && !o.kernel_working_set_purge;
                            if was_v4_balanced {
                                cfg.clean_options.standby_list = false;
                                cfg.clean_options.standby_list_low_priority = true;
                                cfg.clean_options.combine_memory_lists = false;
                            }
                            for proc_name in ["audiodg.exe", "vmmem", "vmmemWSL"] {
                                let _ = cfg.add_exclusion(proc_name);
                            }
                            cfg.schema_version = 5;
                            migrated = true;
                        }
                        cfg.auto_clean_threshold_percent = cfg
                            .auto_clean_threshold_percent
                            .clamp(THRESHOLD_MIN, THRESHOLD_MAX);
                        cfg.auto_clean_cooldown_secs = cfg
                            .auto_clean_cooldown_secs
                            .clamp(COOLDOWN_MIN_SECS, COOLDOWN_MAX_SECS);
                        cfg.auto_clean_interval_mins = cfg
                            .auto_clean_interval_mins
                            .clamp(INTERVAL_MIN_MINS, INTERVAL_MAX_MINS);
                        cfg.refresh_interval_ms =
                            cfg.refresh_interval_ms.clamp(REFRESH_MIN_MS, REFRESH_MAX_MS);
                        if migrated {
                            let _ = cfg.save();
                        }
                        i18n::set_active_language(cfg.language);
                        return cfg;
                    }
                    Err(_) => {
                        let bak = path.with_extension("json.bak");
                        let _ = fs::copy(&path, bak);
                        CONFIG_CORRUPT_WARNING.store(true, Ordering::Relaxed);
                    }
                }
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
        atomic_write(&path, json.as_bytes()).map_err(|e| format!("{}: {e}", s.err_config_save))
    }

    pub fn add_exclusion(&mut self, name: &str) -> bool {
        let normalized = normalize_process_name(name);
        if normalized.is_empty() {
            return false;
        }
        if self
            .exclusions
            .iter()
            .any(|e| normalize_process_name(e).eq_ignore_ascii_case(&normalized))
        {
            return false;
        }
        self.exclusions.push(normalized);
        true
    }

    pub fn remove_exclusion(&mut self, name: &str) -> bool {
        let raw_trimmed = name.trim();
        let normalized = normalize_process_name(name);
        if raw_trimmed.is_empty() {
            return false;
        }
        let before = self.exclusions.len();
        self.exclusions.retain(|e| {
            !e.eq_ignore_ascii_case(raw_trimmed)
                && !normalize_process_name(e).eq_ignore_ascii_case(&normalized)
        });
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
    let fallback_entry = entry.clone();
    with_history_lock(
        || {
            let mut entries = load_history();
            entries.insert(0, entry);
            entries.truncate(100);
            let path = history_path();
            if let Ok(json) = serde_json::to_string_pretty(&entries) {
                let _ = atomic_write(&path, json.as_bytes());
            }
            entries
        },
        || {
            let mut entries = load_history();
            entries.insert(0, fallback_entry);
            entries.truncate(100);
            entries
        },
    )
}

pub fn clear_history() {
    with_history_lock(
        || {
            let path = history_path();
            let _ = atomic_write(&path, b"[]");
        },
        || {},
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_exclusions_case_insensitive() {
        let mut cfg = AppConfig::default();
        assert!(cfg.add_exclusion("MyApp.exe"));
        assert!(!cfg.add_exclusion("myapp.exe"));
        assert!(!cfg.add_exclusion("myapp"));
        assert!(cfg.remove_exclusion("MYAPP.EXE"));
        assert!(!cfg.remove_exclusion("myapp.exe"));
    }

    #[test]
    fn test_exclusions_normalization_and_matching() {
        let mut cfg = AppConfig::default();
        assert!(cfg.add_exclusion("chrome"));
        assert!(cfg.exclusions.iter().any(|e| e == "chrome.exe"));
        assert!(cfg.add_exclusion("Secure System"));
        assert!(cfg.exclusions.iter().any(|e| e == "Secure System"));

        let set: HashSet<String> = ["chrome", "system"].into_iter().map(String::from).collect();
        assert!(is_process_excluded("chrome.exe", &set));
        assert!(is_process_excluded("System", &set));
        assert!(!is_process_excluded("system.exe", &set));
    }

    #[test]
    fn test_partial_config_and_unknown_lang() {
        let raw = r#"{"language": "unknown_locale", "clean_options": {"working_sets": false}}"#;
        let cfg: AppConfig = serde_json::from_str(raw).expect("should parse partial config");
        assert_eq!(cfg.language, Language::Vi);
        assert!(!cfg.clean_options.working_sets);
        assert!(cfg.clean_options.standby_list_low_priority);
        assert!(!cfg.clean_options.standby_list);
        assert!(!cfg.clean_options.combine_memory_lists);
        assert!(!cfg.clean_options.kernel_working_set_purge);
    }

    #[test]
    fn test_default_exclusions_include_audio_and_vm() {
        let excl = default_exclusions();
        assert!(excl.iter().any(|e| e.eq_ignore_ascii_case("audiodg.exe")));
        assert!(excl.iter().any(|e| e.eq_ignore_ascii_case("vmmem")));
        assert!(excl.iter().any(|e| e.eq_ignore_ascii_case("vmmemWSL")));
    }
}
