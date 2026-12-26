use serde::{Deserialize, Serialize};
use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use crate::i18n;
use crate::memory::winapi::{
    nt_success, NtQuerySystemInformation, SystemFileCacheInformation, SystemMemoryListInformation,
    SYSTEM_FILE_CACHE_INFORMATION, SYSTEM_MEMORY_LIST_INFORMATION,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryStats {
    pub physical_total: u64,
    pub physical_available: u64,
    pub physical_used: u64,
    pub physical_percent: f32,

    pub commit_limit: u64,
    pub commit_total: u64,
    pub commit_peak: u64,
    pub commit_percent: f32,

    pub system_cache_bytes: u64,
    pub kernel_paged_bytes: u64,
    pub kernel_nonpaged_bytes: u64,
    pub page_size: u64,

    pub process_count: u32,
    pub thread_count: u32,
    pub handle_count: u32,

    pub standby_list_bytes: Option<u64>,
    pub standby_low_priority_bytes: Option<u64>,
    pub modified_list_bytes: Option<u64>,
    pub free_and_zero_bytes: Option<u64>,
    pub file_cache_working_set_bytes: Option<u64>,
}

impl MemoryStats {
    pub fn collect() -> Result<Self, String> {
        let mut stats = MemoryStats::default();

        unsafe {
            let mut mem = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                dwMemoryLoad: 0,
                ullTotalPhys: 0,
                ullAvailPhys: 0,
                ullTotalPageFile: 0,
                ullAvailPageFile: 0,
                ullTotalVirtual: 0,
                ullAvailVirtual: 0,
                ullAvailExtendedVirtual: 0,
            };
            if GlobalMemoryStatusEx(&mut mem) == 0 {
                return Err(i18n::current().err_mem_status.to_string());
            }

            stats.physical_total = mem.ullTotalPhys;
            stats.physical_available = mem.ullAvailPhys;
            stats.physical_used = mem.ullTotalPhys.saturating_sub(mem.ullAvailPhys);
            stats.physical_percent = if mem.ullTotalPhys > 0 {
                (stats.physical_used as f64 / mem.ullTotalPhys as f64 * 100.0) as f32
            } else {
                mem.dwMemoryLoad as f32
            };
        }

        unsafe {
            let mut perf: PERFORMANCE_INFORMATION = std::mem::zeroed();
            perf.cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
            if GetPerformanceInfo(&mut perf, perf.cb) != 0 {
                let ps = perf.PageSize as u64;
                stats.page_size = if ps > 0 { ps } else { 4096 };
                stats.commit_total = (perf.CommitTotal as u64).saturating_mul(stats.page_size);
                stats.commit_limit = (perf.CommitLimit as u64).saturating_mul(stats.page_size);
                stats.commit_peak = (perf.CommitPeak as u64).saturating_mul(stats.page_size);
                stats.commit_percent = if stats.commit_limit > 0 {
                    (stats.commit_total as f64 / stats.commit_limit as f64 * 100.0) as f32
                } else {
                    0.0
                };
                stats.system_cache_bytes = (perf.SystemCache as u64).saturating_mul(stats.page_size);
                stats.kernel_paged_bytes = (perf.KernelPaged as u64).saturating_mul(stats.page_size);
                stats.kernel_nonpaged_bytes =
                    (perf.KernelNonpaged as u64).saturating_mul(stats.page_size);
                stats.process_count = perf.ProcessCount;
                stats.thread_count = perf.ThreadCount;
                stats.handle_count = perf.HandleCount;
            } else {
                stats.page_size = 4096;
            }
        }

        unsafe {
            let mut list_info = SystemMemoryListInformation::default();
            let mut ret_len: u32 = 0;
            let status = NtQuerySystemInformation(
                SYSTEM_MEMORY_LIST_INFORMATION,
                &mut list_info as *mut _ as *mut std::ffi::c_void,
                std::mem::size_of::<SystemMemoryListInformation>() as u32,
                &mut ret_len,
            );
            if nt_success(status) {
                let ps = stats.page_size;
                let standby_pages: u64 = list_info
                    .page_count_by_priority
                    .iter()
                    .map(|&p| p as u64)
                    .sum();
                let low_prio_pages = list_info.page_count_by_priority[0] as u64;
                let modified_pages = (list_info.modified_page_count as u64)
                    .saturating_add(list_info.modified_no_write_page_count as u64);
                let free_zero_pages = (list_info.free_page_count as u64)
                    .saturating_add(list_info.zero_page_count as u64);

                stats.standby_list_bytes = Some(standby_pages.saturating_mul(ps));
                stats.standby_low_priority_bytes = Some(low_prio_pages.saturating_mul(ps));
                stats.modified_list_bytes = Some(modified_pages.saturating_mul(ps));
                stats.free_and_zero_bytes = Some(free_zero_pages.saturating_mul(ps));
            }
        }

        unsafe {
            let mut fc_info = SystemFileCacheInformation::default();
            let mut ret_len: u32 = 0;
            let status = NtQuerySystemInformation(
                SYSTEM_FILE_CACHE_INFORMATION,
                &mut fc_info as *mut _ as *mut std::ffi::c_void,
                std::mem::size_of::<SystemFileCacheInformation>() as u32,
                &mut ret_len,
            );
            if nt_success(status) {
                stats.file_cache_working_set_bytes = Some(fc_info.current_size as u64);
            }
        }

        Ok(stats)
    }
}
