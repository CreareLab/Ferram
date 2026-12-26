use std::os::windows::process::CommandExt;
use std::process::Command;

use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};

use crate::i18n;
use crate::memory::winapi::{is_elevated, to_wide_null};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const REG_VALUE_NAME: &str = "Ferram";
const TASK_NAME: &str = "FerramAutoStart";

#[derive(Debug, Clone, PartialEq, Eq)]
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

pub fn enable() -> Result<AutoStartMode, String> {
    let s = i18n::current();
    let exe = std::env::current_exe().map_err(|e| format!("{}: {e}", s.err_exe_path))?;
    let exe_str = exe.to_string_lossy().to_string();

    if is_elevated() {
        let _ = remove_registry_run();

        let tr_cmd = format!("\"{}\" --minimized", exe_str);
        let output = Command::new("schtasks.exe")
            .args([
                "/Create",
                "/TN",
                TASK_NAME,
                "/TR",
                &tr_cmd,
                "/SC",
                "ONLOGON",
                "/RL",
                "HIGHEST",
                "/F",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("{}: {e}", s.err_schtasks_run))?;

        if output.status.success() {
            return Ok(AutoStartMode::ScheduledTaskElevated);
        }
    }

    set_registry_run(&format!("\"{}\" --minimized", exe_str))?;
    Ok(AutoStartMode::RegistryCurrentUser)
}

pub fn disable() -> Result<(), String> {
    let _ = remove_scheduled_task();
    let _ = remove_registry_run();
    Ok(())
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
    unsafe {
        let subkey = to_wide_null(RUN_SUBKEY);
        let val_name = to_wide_null(REG_VALUE_NAME);
        let mut hkey = std::ptr::null_mut();

        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey) != 0 {
            return Ok(());
        }
        let _ = RegDeleteValueW(hkey, val_name.as_ptr());
        RegCloseKey(hkey);
        Ok(())
    }
}
