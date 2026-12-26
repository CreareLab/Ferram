use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, LUID};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LookupPrivilegeValueW, TokenElevation,
    LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::System::LibraryLoader::{
    SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::i18n;

pub type NtStatus = i32;

pub const STATUS_SUCCESS: NtStatus = 0;
pub const STATUS_PRIVILEGE_NOT_HELD: NtStatus = 0xC0000061u32 as i32;
pub const STATUS_ACCESS_DENIED: NtStatus = 0xC0000022u32 as i32;
pub const STATUS_NOT_IMPLEMENTED: NtStatus = 0xC0000002u32 as i32;
pub const STATUS_INVALID_INFO_CLASS: NtStatus = 0xC0000003u32 as i32;

pub const SYSTEM_FILE_CACHE_INFORMATION: u32 = 21;
pub const SYSTEM_MEMORY_LIST_INFORMATION: u32 = 80;
pub const SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION: u32 = 130;
pub const SYSTEM_REGISTRY_RECONCILIATION_INFORMATION: u32 = 155;

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemMemoryListCommand {
    MemoryEmptyWorkingSets = 2,
    MemoryFlushModifiedList = 3,
    MemoryPurgeStandbyList = 4,
    MemoryPurgeLowPriorityStandbyList = 5,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemMemoryListInformation {
    pub zero_page_count: usize,
    pub free_page_count: usize,
    pub modified_page_count: usize,
    pub modified_no_write_page_count: usize,
    pub bad_page_count: usize,
    pub page_count_by_priority: [usize; 8],
    pub repurposed_pages_by_priority: [usize; 8],
    pub modified_page_count_page_file: usize,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemFileCacheInformation {
    pub current_size: usize,
    pub peak_size: usize,
    pub page_fault_count: u32,
    pub minimum_working_set: usize,
    pub maximum_working_set: usize,
    pub current_size_including_transition_in_pages: usize,
    pub peak_size_including_transition_in_pages: usize,
    pub transition_repurpose_count: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct MemoryCombineInformationEx {
    pub handle: usize,
    pub pages_combined: usize,
    pub flags: u32,
}

#[link(name = "ntdll")]
extern "system" {
    pub fn NtQuerySystemInformation(
        system_information_class: u32,
        system_information: *mut std::ffi::c_void,
        system_information_length: u32,
        return_length: *mut u32,
    ) -> NtStatus;

    pub fn NtSetSystemInformation(
        system_information_class: u32,
        system_information: *mut std::ffi::c_void,
        system_information_length: u32,
    ) -> NtStatus;
}

pub fn harden_dll_search_path() {
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
}

pub fn nt_success(status: NtStatus) -> bool {
    status >= 0
}

pub fn nt_status_description(status: NtStatus) -> String {
    let s = i18n::current();
    match status {
        STATUS_SUCCESS => s.nt_success.to_string(),
        STATUS_PRIVILEGE_NOT_HELD => s.nt_priv_not_held.to_string(),
        STATUS_ACCESS_DENIED => s.nt_access_denied.to_string(),
        STATUS_NOT_IMPLEMENTED | STATUS_INVALID_INFO_CLASS => s.nt_not_supported.to_string(),
        other => format!("NTSTATUS 0x{:08X}", other as u32),
    }
}

pub fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

pub fn set_privilege(privilege_name: &str, enable: bool) -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        ) == 0
        {
            return false;
        }

        let wide_name = to_wide_null(privilege_name);
        let mut luid = LUID {
            LowPart: 0,
            HighPart: 0,
        };
        if LookupPrivilegeValueW(std::ptr::null(), wide_name.as_ptr(), &mut luid) == 0 {
            CloseHandle(token);
            return false;
        }

        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: if enable { SE_PRIVILEGE_ENABLED } else { 0 },
            }],
        };

        let ok = AdjustTokenPrivileges(
            token,
            0,
            &tp,
            std::mem::size_of::<TOKEN_PRIVILEGES>() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let err = GetLastError();
        CloseHandle(token);

        ok != 0 && err == 0
    }
}

pub fn enable_privilege(privilege_name: &str) -> bool {
    set_privilege(privilege_name, true)
}

pub fn disable_privilege(privilege_name: &str) -> bool {
    set_privilege(privilege_name, false)
}

#[derive(Debug, Default, Clone)]
pub struct PrivilegeReport {
    pub is_admin: bool,
    pub profile_single_process: bool,
    pub increase_quota: bool,
    pub debug: bool,
}

pub fn enable_all_memory_privileges() -> PrivilegeReport {
    PrivilegeReport {
        is_admin: is_elevated(),
        profile_single_process: enable_privilege("SeProfileSingleProcessPrivilege"),
        increase_quota: enable_privilege("SeIncreaseQuotaPrivilege"),
        debug: enable_privilege("SeDebugPrivilege"),
    }
}

pub fn disable_all_memory_privileges() {
    let _ = disable_privilege("SeDebugPrivilege");
    let _ = disable_privilege("SeProfileSingleProcessPrivilege");
    let _ = disable_privilege("SeIncreaseQuotaPrivilege");
}

static PRIV_REFCOUNT: Mutex<usize> = Mutex::new(0);

pub struct ScopedPrivileges;

impl ScopedPrivileges {
    pub fn acquire() -> (Self, PrivilegeReport) {
        let mut guard = PRIV_REFCOUNT.lock().unwrap_or_else(|e| e.into_inner());
        *guard += 1;
        let report = enable_all_memory_privileges();
        (Self, report)
    }
}

impl Drop for ScopedPrivileges {
    fn drop(&mut self) {
        let mut guard = PRIV_REFCOUNT.lock().unwrap_or_else(|e| e.into_inner());
        *guard = guard.saturating_sub(1);
        if *guard == 0 {
            disable_all_memory_privileges();
        }
    }
}

pub fn quote_windows_arg(arg: &str) -> String {
    let needs_quotes = arg.is_empty()
        || arg
            .chars()
            .any(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '"'));
    if !needs_quotes {
        return arg.to_string();
    }

    let mut out = String::with_capacity(arg.len() + 4);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

pub fn relaunch_as_admin(extra_args: &[String]) -> Result<(), String> {
    let s = i18n::current();
    let exe = std::env::current_exe().map_err(|e| format!("{}: {e}", s.err_exe_path))?;
    let exe_str = exe.to_string_lossy();
    let params = extra_args
        .iter()
        .map(|a| quote_windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ");

    let verb = to_wide_null("runas");
    let file = to_wide_null(&exe_str);
    let parameters = to_wide_null(&params);

    unsafe {
        let hinst = ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            if params.is_empty() {
                std::ptr::null()
            } else {
                parameters.as_ptr()
            },
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
        if (hinst as isize) <= 32 {
            Err(format!("{} ({})", s.err_uac_failed, hinst as isize))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_struct_sizes_x64() {
        if cfg!(target_pointer_width = "64") {
            assert_eq!(std::mem::size_of::<SystemMemoryListInformation>(), 176);
            assert_eq!(std::mem::size_of::<SystemFileCacheInformation>(), 64);
            assert_eq!(std::mem::size_of::<MemoryCombineInformationEx>(), 24);
        }
    }

    #[test]
    fn test_quote_windows_arg() {
        assert_eq!(quote_windows_arg("--minimized"), "--minimized");
        assert_eq!(quote_windows_arg(""), "\"\"");
        assert_eq!(quote_windows_arg("hello world"), "\"hello world\"");
        assert_eq!(quote_windows_arg("a\tb"), "\"a\tb\"");
        assert_eq!(
            quote_windows_arg(r"C:\Program Files\Ferram\"),
            r#""C:\Program Files\Ferram\\""#
        );
        assert_eq!(quote_windows_arg(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote_windows_arg(r#"a\"b"#), r#""a\\\"b""#);
    }
}
