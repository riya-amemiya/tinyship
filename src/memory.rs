#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub total: u64,
    pub free: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryInfo {
    pub ram: Usage,
    pub swap: Option<Usage>,
}

impl Usage {
    pub fn used(self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

#[cfg(target_os = "macos")]
mod kernel {
    use std::ffi::{c_int, c_long, c_uint, c_void};

    use super::Usage;

    const PHYSICAL_PAGES: c_int = 200;
    const VIRTUAL_MEMORY_STATISTICS: c_int = 4;
    const STATISTICS_LENGTH: usize = 38;
    const SWAP_USAGE: [c_int; 2] = [2, 5];

    unsafe extern "C" {
        safe fn sysconf(name: c_int) -> c_long;
        safe fn getpagesize() -> c_int;
        safe fn mach_host_self() -> c_uint;
        fn host_statistics64(
            host: c_uint,
            flavor: c_int,
            statistics: *mut u32,
            length: *mut c_uint,
        ) -> c_int;
        fn sysctl(
            name: *const c_int,
            name_length: c_uint,
            value: *mut c_void,
            length: *mut usize,
            new_value: *const c_void,
            new_length: usize,
        ) -> c_int;
    }

    pub fn ram() -> Option<Usage> {
        let page_size = u64::try_from(getpagesize()).ok()?;
        let total = u64::try_from(sysconf(PHYSICAL_PAGES)).ok()?;
        let mut statistics = [0_u32; STATISTICS_LENGTH];
        let mut length = STATISTICS_LENGTH as c_uint;
        let status = unsafe {
            host_statistics64(
                mach_host_self(),
                VIRTUAL_MEMORY_STATISTICS,
                statistics.as_mut_ptr(),
                &raw mut length,
            )
        };
        let [free, _, inactive, ..] = statistics.map(u64::from);
        (status == 0).then(|| Usage {
            total: total * page_size,
            free: (free + inactive) * page_size,
        })
    }

    pub fn swap() -> Option<Usage> {
        let mut usage = [0_u64; 4];
        let mut length = size_of_val(&usage);
        let status = unsafe {
            sysctl(
                SWAP_USAGE.as_ptr(),
                2,
                usage.as_mut_ptr().cast(),
                &raw mut length,
                std::ptr::null(),
                0,
            )
        };
        let [total, free, ..] = usage;
        (status == 0).then_some(Usage { total, free })
    }
}

#[cfg(target_os = "macos")]
pub fn memory_info() -> Option<MemoryInfo> {
    Some(MemoryInfo {
        ram: kernel::ram()?,
        swap: kernel::swap(),
    })
}

#[cfg(not(target_os = "macos"))]
pub fn memory_info() -> Option<MemoryInfo> {
    crate::files::read_file(std::path::Path::new("/proc/meminfo"))
        .map(|content| from_meminfo(&content))
}

#[cfg(any(test, not(target_os = "macos")))]
fn from_meminfo(content: &str) -> MemoryInfo {
    let bytes = |key: &str| {
        content
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| *name == key)
            .and_then(|(_, amount)| {
                amount
                    .trim()
                    .strip_suffix("kB")?
                    .trim_end()
                    .parse::<u64>()
                    .ok()
            })
            .map_or(0, |kilobytes| kilobytes * 1024)
    };
    MemoryInfo {
        ram: Usage {
            total: bytes("MemTotal"),
            free: (bytes("MemFree") + bytes("Buffers") + bytes("Cached") + bytes("SReclaimable"))
                .saturating_sub(bytes("Shmem")),
        },
        swap: Some(Usage {
            total: bytes("SwapTotal"),
            free: bytes("SwapFree"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{MemoryInfo, Usage, from_meminfo, memory_info};

    #[test]
    fn used_memory_is_never_negative() {
        assert_eq!(Usage { total: 5, free: 2 }.used(), 3);
        assert_eq!(Usage { total: 5, free: 6 }.used(), 0);
    }

    #[test]
    fn this_machine_has_memory() {
        assert!(memory_info().is_some_and(|info| info.ram.total > 0 && info.ram.used() > 0));
    }

    #[test]
    fn caches_count_as_free_memory() {
        assert_eq!(
            from_meminfo(
                "MemTotal:       100 kB\nMemFree:  10 kB\nBuffers: 1 kB\nCached: 20 kB\nSwapCached: 7 kB\nSwapTotal: 50 kB\nSwapFree: 30 kB\nShmem: 4 kB\nSReclaimable: 3 kB\nHugePages_Total: 9\n"
            ),
            MemoryInfo {
                ram: Usage {
                    total: 100 * 1024,
                    free: 30 * 1024
                },
                swap: Some(Usage {
                    total: 50 * 1024,
                    free: 30 * 1024
                })
            }
        );
    }

    #[test]
    fn missing_amounts_are_zero() {
        assert_eq!(
            from_meminfo("MemTotal: 1\nMemFree: x kB\nShmem: 5 kB\n"),
            MemoryInfo {
                ram: Usage { total: 0, free: 0 },
                swap: Some(Usage { total: 0, free: 0 })
            }
        );
    }
}
