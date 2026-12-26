use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};

use windows::core::{BSTR, GUID, HRESULT, VARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::TaskScheduler::{
    ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN,
};
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_Windows, KF_FLAG_DEFAULT,
    SHGetKnownFolderPath,
};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, TOKEN_DUPLICATE, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::i18n;
use crate::memory::cleaner::utf16_cstr_to_string;
use crate::memory::winapi::{is_elevated, to_wide_null};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const REG_VALUE_NAME: &str = "Ferram";
const TASK_NAME: &str = "FerramAutoStart";

const RPC_E_CHANGED_MODE_HR: HRESULT = HRESULT(0x8001_0106u32 as i32);
const HRESULT_FILE_NOT_FOUND: HRESULT = HRESULT(0x8007_0002u32 as i32);
const HRESULT_PATH_NOT_FOUND: HRESULT = HRESULT(0x8007_0003u32 as i32);
const HRESULT_ACCESS_DENIED: HRESULT = HRESULT(0x8007_0005u32 as i32);

const DISABLE_MAX_PRIVILEGE: u32 = 0x1;
const LUA_TOKEN: u32 = 0x4;
const SECURITY_IMPERSONATION: i32 = 2;
const OWNER_GROUP_DACL_SECURITY_INFO: u32 = 0x1 | 0x2 | 0x4;

#[link(name = "advapi32")]
extern "system" {
    fn ConvertSidToStringSidW(sid: *mut c_void, str_sid: *mut *mut u16) -> i32;
    fn CreateRestrictedToken(
        existing_token_handle: HANDLE,
        flags: u32,
        disable_sid_count: u32,
        sids_to_disable: *const c_void,
        delete_privilege_count: u32,
        privileges_to_delete: *const c_void,
        restricted_sid_count: u32,
        sids_to_restrict: *const c_void,
        new_token_handle: *mut HANDLE,
    ) -> i32;
    fn DuplicateToken(
        existing_token_handle: HANDLE,
        impersonation_level: i32,
        duplicate_token_handle: *mut HANDLE,
    ) -> i32;
    fn GetFileSecurityW(
        lp_file_name: *const u16,
        requested_information: u32,
        p_security_descriptor: *mut u8,
        n_length: u32,
        lpn_length_needed: *mut u32,
    ) -> i32;
    fn AccessCheck(
        p_security_descriptor: *const u8,
        client_token: HANDLE,
        desired_access: u32,
        generic_mapping: *const [u32; 4],
        privilege_set: *mut u8,
        privilege_set_length: *mut u32,
        granted_access: *mut u32,
        access_status: *mut i32,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(hmem: *mut c_void) -> *mut c_void;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoStartMode {
    Disabled,
    RegistryCurrentUser,
    ScheduledTaskElevated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupMigrationNotice {
    MigratedUnsafeTaskToRegistry,
    LegacyTaskNeedsAdminUpgrade,
}

impl AutoStartMode {
    pub fn is_enabled(&self) -> bool {
        !matches!(self, AutoStartMode::Disabled)
    }

    pub fn label(&self) -> &'static str {
        let s = i18n::current();
        match self {
            AutoStartMode::Disabled => s.autostart_disabled,
            AutoStartMode::RegistryCurrentUser => s.autostart_registry_detail,
            AutoStartMode::ScheduledTaskElevated => s.autostart_task_detail,
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            AutoStartMode::Disabled => 0,
            AutoStartMode::RegistryCurrentUser => 1,
            AutoStartMode::ScheduledTaskElevated => 2,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => AutoStartMode::RegistryCurrentUser,
            2 => AutoStartMode::ScheduledTaskElevated,
            _ => AutoStartMode::Disabled,
        }
    }
}

struct ComScope {
    should_uninit: bool,
}

impl ComScope {
    fn enter() -> Result<Self, HRESULT> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE_HR {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(hr)
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn with_root_task_folder<T>(
    f: impl FnOnce(&ITaskFolder) -> windows::core::Result<T>,
) -> windows::core::Result<T> {
    let _com = ComScope::enter().map_err(windows::core::Error::from)?;
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        service.Connect(
            &VARIANT::default(),
            &VARIANT::default(),
            &VARIANT::default(),
            &VARIANT::default(),
        )?;
        let root = service.GetFolder(&BSTR::from("\\"))?;
        f(&root)
    }
}

pub fn registry_status_fast() -> AutoStartMode {
    if has_registry_run() {
        AutoStartMode::RegistryCurrentUser
    } else {
        AutoStartMode::Disabled
    }
}

pub fn status() -> AutoStartMode {
    if has_scheduled_task() {
        return AutoStartMode::ScheduledTaskElevated;
    }
    if has_registry_run() {
        return AutoStartMode::RegistryCurrentUser;
    }
    AutoStartMode::Disabled
}

fn clean_canonical_path(path: &Path) -> Option<PathBuf> {
    let canon = fs::canonicalize(path).ok()?;
    let raw = canon.to_string_lossy();
    if raw.starts_with(r"\\?\UNC\") || (raw.starts_with(r"\\") && !raw.starts_with(r"\\?\")) {
        return None;
    }
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    Some(PathBuf::from(stripped))
}

fn known_folder_clean_path(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let pwstr = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let mut len = 0usize;
        while *pwstr.0.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(pwstr.0, len + 1);
        let s = utf16_cstr_to_string(slice);
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        if s.is_empty() {
            None
        } else {
            clean_canonical_path(Path::new(&s))
        }
    }
}

fn protected_system_roots() -> Vec<PathBuf> {
    let mut roots = Vec::with_capacity(3);
    for id in [
        &FOLDERID_ProgramFiles,
        &FOLDERID_ProgramFilesX86,
        &FOLDERID_Windows,
    ] {
        if let Some(p) = known_folder_clean_path(id) {
            if !roots.contains(&p) {
                roots.push(p);
            }
        }
    }
    roots
}

fn is_path_under_protected_roots(clean_exe: &Path, clean_roots: &[PathBuf]) -> bool {
    let exe_lower = PathBuf::from(clean_exe.to_string_lossy().to_lowercase());
    clean_roots.iter().any(|root| {
        let root_lower = PathBuf::from(root.to_string_lossy().to_lowercase());
        exe_lower.starts_with(&root_lower)
    })
}

fn is_writable_by_standard_user(path: &Path) -> bool {
    let wide = to_wide_null(&path.to_string_lossy());
    unsafe {
        let mut tok: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut tok) == 0 {
            return true;
        }
        let mut lua_tok: HANDLE = std::ptr::null_mut();
        let ok_restrict = CreateRestrictedToken(
            tok,
            DISABLE_MAX_PRIVILEGE | LUA_TOKEN,
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            &mut lua_tok,
        );
        CloseHandle(tok);
        if ok_restrict == 0 {
            return true;
        }

        let mut imp_tok: HANDLE = std::ptr::null_mut();
        let ok_dup = DuplicateToken(lua_tok, SECURITY_IMPERSONATION, &mut imp_tok);
        CloseHandle(lua_tok);
        if ok_dup == 0 {
            return true;
        }

        let mut needed: u32 = 0;
        let _ = GetFileSecurityW(
            wide.as_ptr(),
            OWNER_GROUP_DACL_SECURITY_INFO,
            std::ptr::null_mut(),
            0,
            &mut needed,
        );
        if needed == 0 {
            CloseHandle(imp_tok);
            return true;
        }
        let mut sd = vec![0u8; needed as usize];
        if GetFileSecurityW(
            wide.as_ptr(),
            OWNER_GROUP_DACL_SECURITY_INFO,
            sd.as_mut_ptr(),
            needed,
            &mut needed,
        ) == 0
        {
            CloseHandle(imp_tok);
            return true;
        }

        // FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_GENERIC_EXECUTE, FILE_ALL_ACCESS
        let mapping = [0x0012_0089u32, 0x0012_0116, 0x0012_00A0, 0x001F_01FF];
        let mut privset = [0u8; 64];
        let mut granted = 0u32;
        let mut status = 0i32;

        // Check write/append/create/delete/DACL-change/take-ownership rights
        for mask in [0x0002u32, 0x0004, 0x0001_0000, 0x0004_0000, 0x0008_0000] {
            let mut ps_len = privset.len() as u32;
            if AccessCheck(
                sd.as_ptr(),
                imp_tok,
                mask,
                &mapping,
                privset.as_mut_ptr(),
                &mut ps_len,
                &mut granted,
                &mut status,
            ) != 0
                && status != 0
                && granted != 0
            {
                CloseHandle(imp_tok);
                return true;
            }
        }

        CloseHandle(imp_tok);
        false
    }
}

pub fn is_safe_for_elevated_task(exe: &Path) -> bool {
    let Some(clean_exe) = clean_canonical_path(exe) else {
        return false;
    };
    let roots = protected_system_roots();
    if !is_path_under_protected_roots(&clean_exe, &roots) {
        return false;
    }
    if is_writable_by_standard_user(&clean_exe) {
        return false;
    }
    if let Some(parent) = clean_exe.parent() {
        if is_writable_by_standard_user(parent) {
            return false;
        }
    }
    true
}

pub fn is_current_exe_in_protected_dir() -> bool {
    std::env::current_exe()
        .ok()
        .map(|p| is_safe_for_elevated_task(&p))
        .unwrap_or(false)
}

pub fn enable() -> Result<AutoStartMode, String> {
    let s = i18n::current();
    let exe = std::env::current_exe().map_err(|e| format!("{}: {e}", s.err_exe_path))?;
    let clean_exe = clean_canonical_path(&exe).unwrap_or(exe);
    let exe_str = clean_exe.to_string_lossy().to_string();

    if is_elevated() {
        if is_safe_for_elevated_task(&clean_exe) {
            let _ = remove_registry_run();
            create_elevated_scheduled_task(&exe_str)?;
            return Ok(AutoStartMode::ScheduledTaskElevated);
        } else if has_scheduled_task() {
            let _ = remove_scheduled_task();
        }
    }

    set_registry_run(&format!("\"{}\" --minimized", exe_str))?;
    Ok(AutoStartMode::RegistryCurrentUser)
}

pub fn disable() -> Result<(), String> {
    remove_registry_run()?;
    if has_scheduled_task() {
        remove_scheduled_task()?;
    }
    Ok(())
}

pub fn reconcile_on_startup() -> (AutoStartMode, Option<StartupMigrationNotice>) {
    let task_state = inspect_existing_task();
    match task_state {
        ExistingTaskState::NotFound => (registry_status_fast(), None),
        ExistingTaskState::AccessDenied => {
            let notice = if !is_elevated() && !is_current_exe_in_protected_dir() {
                Some(StartupMigrationNotice::LegacyTaskNeedsAdminUpgrade)
            } else {
                None
            };
            (AutoStartMode::ScheduledTaskElevated, notice)
        }
        ExistingTaskState::Found { xml } => {
            let cur_exe = std::env::current_exe()
                .ok()
                .and_then(|p| clean_canonical_path(&p));
            let cmd_path = extract_xml_command(&xml).and_then(|c| clean_canonical_path(Path::new(&c)));
            let is_modern = is_modern_task_xml(&xml);
            let cmd_safe = cmd_path
                .as_ref()
                .map(|p| is_safe_for_elevated_task(p))
                .unwrap_or(false);
            let matches_current = match (&cur_exe, &cmd_path) {
                (Some(a), Some(b)) => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
                _ => false,
            };

            if is_modern && cmd_safe && matches_current {
                return (AutoStartMode::ScheduledTaskElevated, None);
            }

            if is_elevated() {
                if let Some(ref clean_exe) = cur_exe {
                    let exe_str = clean_exe.to_string_lossy().to_string();
                    if is_safe_for_elevated_task(clean_exe) {
                        if create_elevated_scheduled_task(&exe_str).is_ok() {
                            let _ = remove_registry_run();
                            return (AutoStartMode::ScheduledTaskElevated, None);
                        }
                    } else {
                        let _ = remove_scheduled_task();
                        if set_registry_run(&format!("\"{}\" --minimized", exe_str)).is_ok() {
                            return (
                                AutoStartMode::RegistryCurrentUser,
                                Some(StartupMigrationNotice::MigratedUnsafeTaskToRegistry),
                            );
                        }
                        return (
                            AutoStartMode::Disabled,
                            Some(StartupMigrationNotice::MigratedUnsafeTaskToRegistry),
                        );
                    }
                }
                (AutoStartMode::ScheduledTaskElevated, None)
            } else {
                (
                    AutoStartMode::ScheduledTaskElevated,
                    Some(StartupMigrationNotice::LegacyTaskNeedsAdminUpgrade),
                )
            }
        }
    }
}

enum ExistingTaskState {
    NotFound,
    AccessDenied,
    Found { xml: String },
}

fn inspect_existing_task() -> ExistingTaskState {
    let res = with_root_task_folder(|folder| unsafe {
        let task = folder.GetTask(&BSTR::from(TASK_NAME))?;
        let xml_bstr = task.Xml()?;
        Ok(xml_bstr.to_string())
    });
    match res {
        Ok(xml) => ExistingTaskState::Found { xml },
        Err(e) if e.code() == HRESULT_ACCESS_DENIED => ExistingTaskState::AccessDenied,
        Err(_) => ExistingTaskState::NotFound,
    }
}

fn is_modern_task_xml(xml: &str) -> bool {
    xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>")
        && xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>")
        && xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>")
}

fn extract_xml_command(xml: &str) -> Option<String> {
    let start = xml.find("<Command>")? + "<Command>".len();
    let end = xml[start..].find("</Command>")? + start;
    let raw = xml[start..end].trim().trim_matches('"');
    Some(xml_unescape(raw))
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn xml_unescape(input: &str) -> String {
    input
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn current_user_sid() -> Option<String> {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut needed: u32 = 0;
        let _ = GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            CloseHandle(token);
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr() as *mut c_void,
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }

        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut wide_ptr: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(tu.User.Sid, &mut wide_ptr) == 0 || wide_ptr.is_null() {
            return None;
        }

        let mut len = 0usize;
        while *wide_ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(wide_ptr, len + 1);
        let sid_str = utf16_cstr_to_string(slice);
        let _ = LocalFree(wide_ptr as *mut c_void);
        if sid_str.is_empty() {
            None
        } else {
            Some(sid_str)
        }
    }
}

fn build_task_xml(exe_path: &str, user_sid: Option<&str>) -> String {
    let escaped_exe = xml_escape(exe_path);
    let user_tag = match user_sid {
        Some(sid) if !sid.is_empty() => format!("<UserId>{}</UserId>", xml_escape(sid)),
        _ => String::new(),
    };

    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      {user_tag}
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      {user_tag}
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{escaped_exe}</Command>
      <Arguments>--minimized</Arguments>
    </Exec>
  </Actions>
</Task>"#
    )
}

fn create_elevated_scheduled_task(exe_str: &str) -> Result<(), String> {
    let s = i18n::current();
    let sid = current_user_sid();
    let xml = build_task_xml(exe_str, sid.as_deref());

    with_root_task_folder(|folder| unsafe {
        let _registered = folder.RegisterTask(
            &BSTR::from(TASK_NAME),
            &BSTR::from(xml.as_str()),
            TASK_CREATE_OR_UPDATE.0,
            &VARIANT::default(),
            &VARIANT::default(),
            TASK_LOGON_INTERACTIVE_TOKEN,
            &VARIANT::default(),
        )?;
        Ok(())
    })
    .map_err(|e| format!("{} (0x{:08X})", s.err_schtasks_run, e.code().0 as u32))
}

fn has_scheduled_task() -> bool {
    matches!(
        inspect_existing_task(),
        ExistingTaskState::Found { .. } | ExistingTaskState::AccessDenied
    )
}

fn remove_scheduled_task() -> Result<(), String> {
    let s = i18n::current();
    let res = with_root_task_folder(|folder| unsafe { folder.DeleteTask(&BSTR::from(TASK_NAME), 0) });
    match res {
        Ok(()) => Ok(()),
        Err(e) if e.code() == HRESULT_FILE_NOT_FOUND || e.code() == HRESULT_PATH_NOT_FOUND => {
            Ok(())
        }
        Err(_) => Err(s.err_task_delete.to_string()),
    }
}

fn has_registry_run() -> bool {
    unsafe {
        let subkey = to_wide_null(RUN_SUBKEY);
        let val_name = to_wide_null(REG_VALUE_NAME);
        let mut hkey = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let mut data_len: u32 = 0;
        let exists = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut data_len,
        ) == 0;
        RegCloseKey(hkey);
        exists
    }
}

fn set_registry_run(command_line: &str) -> Result<(), String> {
    let s = i18n::current();
    unsafe {
        let subkey = to_wide_null(RUN_SUBKEY);
        let val_name = to_wide_null(REG_VALUE_NAME);
        let val_data = to_wide_null(command_line);
        let mut hkey = std::ptr::null_mut();

        let open_rc = RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey);
        if open_rc != 0 {
            return Err(format!("{} ({})", s.err_reg_open, open_rc));
        }

        let set_rc = RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_SZ,
            val_data.as_ptr() as *const u8,
            (val_data.len() * 2) as u32,
        );
        RegCloseKey(hkey);

        if set_rc != 0 {
            return Err(format!("{} ({})", s.err_reg_write, set_rc));
        }
        Ok(())
    }
}

fn remove_registry_run() -> Result<(), String> {
    let s = i18n::current();
    unsafe {
        let subkey = to_wide_null(RUN_SUBKEY);
        let val_name = to_wide_null(REG_VALUE_NAME);
        let mut hkey = std::ptr::null_mut();

        let open_rc = RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey);
        if open_rc == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_rc != 0 {
            if !has_registry_run() {
                return Ok(());
            }
            return Err(format!("{} ({})", s.err_reg_open, open_rc));
        }
        let del_rc = RegDeleteValueW(hkey, val_name.as_ptr());
        RegCloseKey(hkey);
        if del_rc == 0 || del_rc == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("{} ({})", s.err_reg_write, del_rc))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_protected_root_boundary_check() {
        let roots = vec![
            PathBuf::from(r"C:\Program Files"),
            PathBuf::from(r"C:\Windows"),
        ];
        assert!(is_path_under_protected_roots(
            Path::new(r"C:\program files\Ferram\ferram.exe"),
            &roots
        ));
        assert!(!is_path_under_protected_roots(
            Path::new(r"C:\Program Files_Evil\ferram.exe"),
            &roots
        ));
        assert!(!is_path_under_protected_roots(
            Path::new(r"C:\Users\Alice\Downloads\ferram.exe"),
            &roots
        ));
    }

    #[test]
    fn test_task_xml_roundtrip_and_modern_detection() {
        let xml = build_task_xml(r"C:\Program Files\R&D\ferram.exe", Some("S-1-5-21-1000"));
        assert!(is_modern_task_xml(&xml));
        assert_eq!(
            extract_xml_command(&xml).as_deref(),
            Some(r"C:\Program Files\R&D\ferram.exe")
        );
        assert!(xml.contains("<UserId>S-1-5-21-1000</UserId>"));
    }

    #[test]
    fn test_known_folders_and_dacl_check() {
        let roots = protected_system_roots();
        assert!(!roots.is_empty());
        assert!(is_writable_by_standard_user(&std::env::temp_dir()));
    }
}
