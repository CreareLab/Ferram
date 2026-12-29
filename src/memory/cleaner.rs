use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Memory::{SetProcessWorkingSetSizeEx, SetSystemFileCacheSize};
use windows_sys::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::config::{is_process_excluded, normalize_process_name};
use crate::i18n;
use crate::memory::stats::MemoryStats;
use crate::memory::winapi::{
    nt_status_description, nt_success, MemoryCombineInformationEx, NtSetSystemInformation,
    ScopedPrivileges, SystemFileCacheInformation, SystemMemoryListCommand,
    SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION, SYSTEM_FILE_CACHE_INFORMATION,
    SYSTEM_MEMORY_LIST_INFORMATION, SYSTEM_REGISTRY_RECONCILIATION_INFORMATION,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CleanOptions {
    pub working_sets: bool,
    pub system_file_cache: bool,
    pub modified_page_list: bool,
    pub standby_list: bool,
    pub standby_list_low_priority: bool,
    pub combine_memory_lists: bool,
    pub registry_cache: bool,
    pub kernel_working_set_purge: bool,
}

impl Default for CleanOptions {
    fn default() -> Self {
        Self {
            working_sets: true,
            system_file_cache: true,
            modified_page_list: false,
            standby_list: false,
            standby_list_low_priority: true,
            combine_memory_lists: false,
            registry_cache: true,
            kernel_working_set_purge: false,
        }
    }
}

impl CleanOptions {
    pub fn gentle() -> Self {
        Self {
            working_sets: true,
            system_file_cache: false,
            modified_page_list: false,
            standby_list: false,
            standby_list_low_priority: true,
            combine_memory_lists: false,
            registry_cache: false,
            kernel_working_set_purge: false,
        }
    }

    pub fn deep() -> Self {
        Self {
            working_sets: true,
            system_file_cache: true,
            modified_page_list: true,
            standby_list: true,
            standby_list_low_priority: false,
            combine_memory_lists: true,
            registry_cache: true,
            kernel_working_set_purge: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanStepResult {
    pub name: String,
    pub success: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanReport {
    pub trigger: String,
    pub timestamp: String,
    pub is_admin: bool,
    pub before: MemoryStats,
    pub after: MemoryStats,
    pub physical_freed_bytes: i64,
    pub standby_freed_bytes: Option<i64>,
    pub processes_trimmed: usize,
    pub processes_excluded: usize,
    pub pages_combined: usize,
    pub duration_ms: u64,
    pub steps: Vec<CleanStepResult>,
}

pub fn run_clean(
    options: &CleanOptions,
    exclusions: &[String],
    trigger: &str,
) -> Result<CleanReport, String> {
    run_clean_ext(options, exclusions, trigger, false)
}

pub fn run_clean_ext(
    options: &CleanOptions,
    exclusions: &[String],
    trigger: &str,
    protect_foreground: bool,
) -> Result<CleanReport, String> {
    let start = std::time::Instant::now();
    let (_priv_guard, privs) = ScopedPrivileges::acquire();
    let before = MemoryStats::collect()?;

    let mut steps = Vec::new();
    let mut processes_trimmed = 0usize;
    let mut processes_excluded = 0usize;
    let mut pages_combined = 0usize;

    let excluded_set: HashSet<String> = exclusions.iter().map(|s| s.to_lowercase()).collect();

    let s = i18n::current();

    if options.system_file_cache {
        match flush_system_file_cache() {
            Ok(()) => steps.push(CleanStepResult {
                name: s.tgt_file_cache.to_string(),
                success: true,
                detail: s.step_file_cache_ok.to_string(),
            }),
            Err(msg) => steps.push(CleanStepResult {
                name: s.tgt_file_cache.to_string(),
                success: false,
                detail: msg,
            }),
        }
    }

    if options.modified_page_list {
        match run_memory_list_command(SystemMemoryListCommand::MemoryFlushModifiedList) {
            Ok(()) => steps.push(CleanStepResult {
                name: s.tgt_modified.to_string(),
                success: true,
                detail: s.step_modified_ok.to_string(),
            }),
            Err(msg) => steps.push(CleanStepResult {
                name: s.tgt_modified.to_string(),
                success: false,
                detail: msg,
            }),
        }
    }

    if options.standby_list {
        match run_memory_list_command(SystemMemoryListCommand::MemoryPurgeStandbyList) {
            Ok(()) => steps.push(CleanStepResult {
                name: s.tgt_standby.to_string(),
                success: true,
                detail: s.step_standby_ok.to_string(),
            }),
            Err(msg) => steps.push(CleanStepResult {
                name: s.tgt_standby.to_string(),
                success: false,
                detail: msg,
            }),
        }
    } else if options.standby_list_low_priority {
        match run_memory_list_command(SystemMemoryListCommand::MemoryPurgeLowPriorityStandbyList) {
            Ok(()) => steps.push(CleanStepResult {
                name: s.tgt_standby_low.to_string(),
                success: true,
                detail: s.step_standby_low_ok.to_string(),
            }),
            Err(msg) => steps.push(CleanStepResult {
                name: s.tgt_standby_low.to_string(),
                success: false,
                detail: msg,
            }),
        }
    }

    if options.working_sets {
        let fg_pid = if protect_foreground {
            active_foreground_pid()
        } else {
            None
        };
        let (trimmed, skipped_excl, failed_perm) = trim_all_processes(&excluded_set, fg_pid);
        processes_trimmed = trimmed;
        processes_excluded = skipped_excl;

        let mut detail = format!("{} {}", s.step_trimmed, trimmed);
        if skipped_excl > 0 {
            detail.push_str(&format!(", {} {}", s.step_excluded, skipped_excl));
        }
        if failed_perm > 0 {
            detail.push_str(&format!(", {} {}", failed_perm, s.step_skipped_protected));
        }

        steps.push(CleanStepResult {
            name: s.tgt_working_sets.to_string(),
            success: trimmed > 0,
            detail,
        });
    }

    if options.kernel_working_set_purge {
        match run_memory_list_command(SystemMemoryListCommand::MemoryEmptyWorkingSets) {
            Ok(()) => steps.push(CleanStepResult {
                name: s.tgt_kernel_ws.to_string(),
                success: true,
                detail: s.step_kernel_ws_ok.to_string(),
            }),
            Err(msg) => steps.push(CleanStepResult {
                name: s.tgt_kernel_ws.to_string(),
                success: false,
                detail: msg,
            }),
        }
    }

    if options.combine_memory_lists {
        match combine_memory_lists() {
            Ok(pages) => {
                pages_combined = pages;
                let mb = (pages as f64 * before.page_size.max(4096) as f64) / (1024.0 * 1024.0);
                steps.push(CleanStepResult {
                    name: s.tgt_combine.to_string(),
                    success: true,
                    detail: format!("{}: {} (~{:.1} MB)", s.step_combine_ok, pages, mb),
                });
            }
            Err(msg) => steps.push(CleanStepResult {
                name: s.tgt_combine.to_string(),
                success: false,
                detail: msg,
            }),
        }
    }

    if options.registry_cache {
        match flush_registry_cache() {
            Ok(()) => steps.push(CleanStepResult {
                name: s.tgt_registry.to_string(),
                success: true,
                detail: s.step_registry_ok.to_string(),
            }),
            Err(msg) => steps.push(CleanStepResult {
                name: s.tgt_registry.to_string(),
                success: false,
                detail: msg,
            }),
        }
    }

    let after = MemoryStats::collect().unwrap_or_else(|_| before.clone());

    let physical_freed_bytes = before.physical_used as i64 - after.physical_used as i64;
    let standby_freed_bytes = match (before.standby_list_bytes, after.standby_list_bytes) {
        (Some(b), Some(a)) => Some(b as i64 - a as i64),
        _ => None,
    };

    Ok(CleanReport {
        trigger: trigger.to_string(),
        timestamp: chrono::Local::now().format("%H:%M:%S %d/%m/%Y").to_string(),
        is_admin: privs.is_admin,
        before,
        after,
        physical_freed_bytes,
        standby_freed_bytes,
        processes_trimmed,
        processes_excluded,
        pages_combined,
        duration_ms: start.elapsed().as_millis() as u64,
        steps,
    })
}

fn run_memory_list_command(cmd: SystemMemoryListCommand) -> Result<(), String> {
    let mut cmd_val: i32 = cmd as i32;
    let status = unsafe {
        NtSetSystemInformation(
            SYSTEM_MEMORY_LIST_INFORMATION,
            &mut cmd_val as *mut i32 as *mut std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        )
    };
    if nt_success(status) {
        Ok(())
    } else {
        Err(nt_status_description(status))
    }
}

fn flush_system_file_cache() -> Result<(), String> {
    let mut fc = SystemFileCacheInformation {
        minimum_working_set: usize::MAX,
        maximum_working_set: usize::MAX,
        ..Default::default()
    };
    let status = unsafe {
        NtSetSystemInformation(
            SYSTEM_FILE_CACHE_INFORMATION,
            &mut fc as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<SystemFileCacheInformation>() as u32,
        )
    };
    if nt_success(status) {
        return Ok(());
    }

    let fallback_ok = unsafe { SetSystemFileCacheSize(usize::MAX, usize::MAX, 0) };
    if fallback_ok != 0 {
        Ok(())
    } else {
        let win32_err = unsafe { GetLastError() };
        Err(format!(
            "{} (Win32 {})",
            nt_status_description(status),
            win32_err
        ))
    }
}

fn combine_memory_lists() -> Result<usize, String> {
    let mut info = MemoryCombineInformationEx::default();
    let status = unsafe {
        NtSetSystemInformation(
            SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION,
            &mut info as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<MemoryCombineInformationEx>() as u32,
        )
    };
    if nt_success(status) {
        Ok(info.pages_combined)
    } else {
        Err(nt_status_description(status))
    }
}

fn flush_registry_cache() -> Result<(), String> {
    let status = unsafe {
        NtSetSystemInformation(
            SYSTEM_REGISTRY_RECONCILIATION_INFORMATION,
            std::ptr::null_mut(),
            0,
        )
    };
    if nt_success(status) {
        Ok(())
    } else {
        Err(nt_status_description(status))
    }
}

pub fn trim_process_by_pid(pid: u32) -> Result<(), String> {
    let s = i18n::current();
    if pid == 0 || pid == 4 {
        return Err(s.err_trim_core.to_string());
    }
    let (_priv_guard, _) = ScopedPrivileges::acquire();
    unsafe {
        let handle: HANDLE = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
            0,
            pid,
        );
        if handle.is_null() {
            return Err(format!("{} (PID {})", s.err_trim_open, pid));
        }

        let ok = EmptyWorkingSet(handle) != 0
            || SetProcessWorkingSetSizeEx(handle, usize::MAX, usize::MAX, 0) != 0;
        CloseHandle(handle);

        if ok {
            Ok(())
        } else {
            Err(format!("{} (PID {})", s.err_trim_ws, pid))
        }
    }
}

pub fn trim_processes_by_name(process_name: &str) -> (usize, usize) {
    let (_priv_guard, _) = ScopedPrivileges::acquire();
    let target = normalize_process_name(process_name).to_lowercase();
    let raw_target = process_name.trim().to_lowercase();
    if target.is_empty() {
        return (0, 0);
    }
    let mut trimmed = 0usize;
    let mut failed = 0usize;

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return (0, 0);
        }

        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let name_lower = utf16_cstr_to_string(&entry.szExeFile).to_lowercase();
                if name_lower == target || name_lower == raw_target {
                    let pid = entry.th32ProcessID;
                    if pid > 4 {
                        let handle = OpenProcess(
                            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                            0,
                            pid,
                        );
                        if !handle.is_null() {
                            let ok = EmptyWorkingSet(handle) != 0
                                || SetProcessWorkingSetSizeEx(handle, usize::MAX, usize::MAX, 0)
                                    != 0;
                            CloseHandle(handle);
                            if ok {
                                trimmed += 1;
                            } else {
                                failed += 1;
                            }
                        } else {
                            failed += 1;
                        }
                    }
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }

    (trimmed, failed)
}

fn active_foreground_pid() -> Option<u32> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        let _ = GetWindowThreadProcessId(fg, &mut pid);
        if pid > 4 && pid != std::process::id() {
            Some(pid)
        } else {
            None
        }
    }
}

fn trim_all_processes(
    excluded_lower: &HashSet<String>,
    protected_fg_pid: Option<u32>,
) -> (usize, usize, usize) {
    let current_pid = std::process::id();
    let mut trimmed = 0usize;
    let mut skipped_excluded = 0usize;
    let mut failed_perm = 0usize;

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return (0, 0, 0);
        }

        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let pid = entry.th32ProcessID;
                let name = utf16_cstr_to_string(&entry.szExeFile);

                if pid == 0 || pid == 4 || pid == current_pid {
                } else if Some(pid) == protected_fg_pid
                    || is_process_excluded(&name, excluded_lower)
                {
                    skipped_excluded += 1;
                } else {
                    let handle = OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                        0,
                        pid,
                    );
                    if !handle.is_null() {
                        let ok = EmptyWorkingSet(handle) != 0
                            || SetProcessWorkingSetSizeEx(handle, usize::MAX, usize::MAX, 0) != 0;
                        CloseHandle(handle);
                        if ok {
                            trimmed += 1;
                        } else {
                            failed_perm += 1;
                        }
                    } else {
                        failed_perm += 1;
                    }
                }

                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }

    (trimmed, skipped_excluded, failed_perm)
}

pub(crate) fn utf16_cstr_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}
