use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::config::is_process_excluded;
use crate::memory::cleaner::utf16_cstr_to_string;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessMemoryInfo {
    pub pid: u32,
    pub name: String,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub peak_working_set_bytes: u64,
    pub exe_path: String,
    pub is_excluded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessGroupSummary {
    pub name: String,
    pub process_count: usize,
    pub pids: Vec<u32>,
    pub total_working_set_bytes: u64,
    pub total_private_bytes: u64,
    pub is_excluded: bool,
}

pub fn list_processes(exclusions: &[String]) -> Vec<ProcessMemoryInfo> {
    list_processes_filtered(exclusions, None, true)
}

pub fn list_processes_filtered(
    exclusions: &[String],
    name_filter: Option<&str>,
    include_exe_path: bool,
) -> Vec<ProcessMemoryInfo> {
    let excluded_set: HashSet<String> = exclusions.iter().map(|s| s.to_lowercase()).collect();
    let filter_lower = name_filter.map(|q| q.to_lowercase());
    let mut list = Vec::with_capacity(256);

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return list;
        }

        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let pid = entry.th32ProcessID;
                let name = utf16_cstr_to_string(&entry.szExeFile);

                let matches_filter = match filter_lower.as_deref() {
                    Some(q) => name.to_lowercase().contains(q),
                    None => true,
                };

                if pid > 0 && matches_filter {
                    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);

                    let mut working_set = 0u64;
                    let mut private_bytes = 0u64;
                    let mut peak_ws = 0u64;
                    let mut exe_path = String::new();

                    if !handle.is_null() {
                        let mut pmc: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
                        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;

                        if GetProcessMemoryInfo(
                            handle,
                            &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                            pmc.cb,
                        ) != 0
                        {
                            working_set = pmc.WorkingSetSize as u64;
                            private_bytes = pmc.PrivateUsage as u64;
                            peak_ws = pmc.PeakWorkingSetSize as u64;
                        }

                        if include_exe_path {
                            let mut path_buf = [0u16; 520];
                            let mut path_len = path_buf.len() as u32;
                            if QueryFullProcessImageNameW(
                                handle,
                                0,
                                path_buf.as_mut_ptr(),
                                &mut path_len,
                            ) != 0
                            {
                                exe_path =
                                    String::from_utf16_lossy(&path_buf[..path_len as usize]);
                            }
                        }

                        CloseHandle(handle);
                    }

                    if working_set > 0 || private_bytes > 0 {
                        let is_excluded = is_process_excluded(&name, &excluded_set);
                        list.push(ProcessMemoryInfo {
                            pid,
                            name,
                            working_set_bytes: working_set,
                            private_bytes,
                            peak_working_set_bytes: peak_ws,
                            exe_path,
                            is_excluded,
                        });
                    }
                }

                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }

    list.sort_by_key(|p| std::cmp::Reverse(p.working_set_bytes));
    list
}

pub fn group_processes(processes: &[ProcessMemoryInfo]) -> Vec<ProcessGroupSummary> {
    let mut map: HashMap<String, ProcessGroupSummary> = HashMap::new();

    for p in processes {
        let key = p.name.to_lowercase();
        let entry = map.entry(key).or_insert_with(|| ProcessGroupSummary {
            name: p.name.clone(),
            process_count: 0,
            pids: Vec::new(),
            total_working_set_bytes: 0,
            total_private_bytes: 0,
            is_excluded: p.is_excluded,
        });
        entry.process_count += 1;
        entry.pids.push(p.pid);
        entry.total_working_set_bytes = entry
            .total_working_set_bytes
            .saturating_add(p.working_set_bytes);
        entry.total_private_bytes = entry.total_private_bytes.saturating_add(p.private_bytes);
        entry.is_excluded = entry.is_excluded || p.is_excluded;
    }

    let mut groups: Vec<ProcessGroupSummary> = map.into_values().collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.total_working_set_bytes));
    groups
}
