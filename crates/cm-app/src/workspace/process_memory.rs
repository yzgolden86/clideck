/// Returns the current working set in bytes, falling back to private usage if zero.
#[cfg(target_os = "windows")]
pub(crate) fn current_process_memory_bytes() -> Option<u64> {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }

    let cb = std::mem::size_of::<ProcessMemoryCountersEx>() as u32;
    let mut counters = ProcessMemoryCountersEx {
        cb,
        ..Default::default()
    };
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, cb) } == 0 {
        return None;
    }
    Some(if counters.working_set_size == 0 {
        counters.private_usage as u64
    } else {
        counters.working_set_size as u64
    })
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn current_process_memory_bytes() -> Option<u64> {
    None
}

/// Formats bytes as a compact status-bar label.
pub(crate) fn format_memory_label(bytes: u64) -> String {
    if bytes < 1_048_576 {
        "<1 MB".to_string()
    } else if bytes < 1_073_741_824 {
        format!("{} MB", (bytes + 524_288) / 1_048_576)
    } else {
        format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_memory_at_status_bar_thresholds() {
        assert_eq!(format_memory_label(0), "<1 MB");
        assert_eq!(format_memory_label(500_000), "<1 MB");
        assert_eq!(format_memory_label(1_048_575), "<1 MB");
        assert_eq!(format_memory_label(1_048_576), "1 MB");
        assert_eq!(format_memory_label(42 * 1_048_576), "42 MB");
        assert_eq!(format_memory_label(42 * 1_048_576 + 524_288), "43 MB");
        assert_eq!(format_memory_label(1_073_741_824), "1.0 GB");
        assert_eq!(format_memory_label(1_500_000_000), "1.4 GB");
        assert_eq!(format_memory_label(1_610_612_736), "1.5 GB");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn reports_current_working_set() {
        assert!(current_process_memory_bytes().is_some_and(|bytes| bytes > 1_000_000));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn memory_is_unavailable_outside_windows() {
        assert_eq!(current_process_memory_bytes(), None);
    }
}
