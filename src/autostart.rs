use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HANDLE};
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::i18n;
use crate::memory::cleaner::utf16_cstr_to_string;
use crate::memory::winapi::{is_elevated, to_wide_null};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const REG_VALUE_NAME: &str = "Ferram";
const TASK_NAME: &str = "FerramAutoStart";

#[link(name = "advapi32")]
extern "system" {
    fn ConvertSidToStringSidW(sid: *mut std::ffi::c_void, str_sid: *mut *mut u16) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(hmem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoStartMode {
    Disabled,
    RegistryCurrentUser,
    ScheduledTaskElevated,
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

fn is_path_under_protected_roots(clean_exe: &Path, clean_roots: &[PathBuf]) -> bool {
    let exe_lower = PathBuf::from(clean_exe.to_string_lossy().to_lowercase());
    clean_roots.iter().any(|root| {
        let root_lower = PathBuf::from(root.to_string_lossy().to_lowercase());
        exe_lower.starts_with(&root_lower)
    })
}

pub fn is_safe_for_elevated_task(exe: &Path) -> bool {
    let Some(clean_exe) = clean_canonical_path(exe) else {
        return false;
    };
    let mut roots = Vec::with_capacity(4);
    for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "SystemRoot"] {
        if let Some(val) = std::env::var_os(var) {
            if let Some(clean_root) = clean_canonical_path(Path::new(&val)) {
                roots.push(clean_root);
            }
        }
    }
    is_path_under_protected_roots(&clean_exe, &roots)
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
            if create_elevated_scheduled_task(&exe_str)? {
                return Ok(AutoStartMode::ScheduledTaskElevated);
            }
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
            buf.as_mut_ptr() as *mut std::ffi::c_void,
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
        let _ = LocalFree(wide_ptr as *mut std::ffi::c_void);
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

fn create_elevated_scheduled_task(exe_str: &str) -> Result<bool, String> {
    let s = i18n::current();
    let sid = current_user_sid();
    let xml = build_task_xml(exe_str, sid.as_deref());

    let mut utf16_bytes = Vec::with_capacity(2 + xml.len() * 2);
    utf16_bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in xml.encode_utf16() {
        utf16_bytes.extend_from_slice(&unit.to_le_bytes());
    }

    let xml_path = std::env::temp_dir().join(format!(
        "ferram_task_{}_{}.xml",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));

    fs::write(&xml_path, &utf16_bytes).map_err(|e| format!("{}: {e}", s.err_schtasks_run))?;
    let xml_path_str = xml_path.to_string_lossy().to_string();

    let output = Command::new("schtasks.exe")
        .args(["/Create", "/TN", TASK_NAME, "/XML", &xml_path_str, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let _ = fs::remove_file(&xml_path);

    let output = output.map_err(|e| format!("{}: {e}", s.err_schtasks_run))?;
    Ok(output.status.success())
}

fn has_scheduled_task() -> bool {
    Command::new("schtasks.exe")
        .args(["/Query", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn remove_scheduled_task() -> Result<(), String> {
    let s = i18n::current();
    let output = Command::new("schtasks.exe")
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("{}: {e}", s.err_task_delete))?;

    if output.status.success() {
        Ok(())
    } else {
        Err(s.err_task_delete.to_string())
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
    fn test_task_xml_settings_and_escaping() {
        let xml = build_task_xml(r"C:\Program Files\R&D\ferram.exe", Some("S-1-5-21-1000"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains(r"<Command>C:\Program Files\R&amp;D\ferram.exe</Command>"));
        assert!(xml.contains("<UserId>S-1-5-21-1000</UserId>"));
    }
}
