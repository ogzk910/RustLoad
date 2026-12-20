#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareProfile {
    pub logical_cpus: usize,
    pub total_ram_mb: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuningProfile {
    pub runtime_workers: usize,
    pub blocking_threads: usize,
    pub peer_limit: usize,
    pub concurrent_init: usize,
    pub connect_timeout_secs: u64,
    pub read_write_timeout_secs: u64,
}

impl TuningProfile {
    pub fn from_hardware(hw: &HardwareProfile) -> Self {
        let cores = hw.logical_cpus.max(1);
        let (runtime_workers, blocking_threads, peer_limit, concurrent_init) = match hw.total_ram_mb
        {
            0..4096 => (cores.clamp(2, 4), 4, 48, 2),
            4096..8192 => (cores.clamp(2, 6), (cores * 2).clamp(4, 8), 80, 3),
            8192..16384 => (cores.clamp(2, 8), (cores * 2).clamp(4, 12), 128, 4),
            _ => (cores.clamp(4, 8), (cores * 2).clamp(8, 16), 192, 6),
        };
        Self {
            runtime_workers,
            blocking_threads,
            peer_limit,
            concurrent_init,
            connect_timeout_secs: 3,
            read_write_timeout_secs: 10,
        }
    }

    pub fn footer_line(&self, lang: crate::i18n::Language) -> String {
        match lang {
            crate::i18n::Language::Russian => format!(
                "Авторежим · {} потоков · до {} пиров",
                self.runtime_workers, self.peer_limit
            ),
            crate::i18n::Language::English => format!(
                "Auto mode · {} threads · up to {} peers",
                self.runtime_workers, self.peer_limit
            ),
        }
    }
}

#[cfg(windows)]
fn total_ram_mb() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok != 0 {
        status.ullTotalPhys / 1024 / 1024
    } else {
        0
    }
}

#[cfg(not(windows))]
fn total_ram_mb() -> u64 {
    0
}

pub fn probe_hardware() -> HardwareProfile {
    let logical_cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    HardwareProfile {
        logical_cpus,
        total_ram_mb: total_ram_mb(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(cores: usize, ram_mb: u64) -> (usize, usize, usize, usize) {
        let profile = TuningProfile::from_hardware(&HardwareProfile {
            logical_cpus: cores,
            total_ram_mb: ram_mb,
        });
        assert_eq!(profile.connect_timeout_secs, 3);
        assert_eq!(profile.read_write_timeout_secs, 10);
        (
            profile.runtime_workers,
            profile.blocking_threads,
            profile.peer_limit,
            profile.concurrent_init,
        )
    }

    #[test]
    fn profile_matches_hardware_table() {
        let cases = [
            ((2, 2048), (2, 4, 48, 2)),
            ((4, 4096), (4, 8, 80, 3)),
            ((4, 8192), (4, 8, 128, 4)),
            ((16, 16383), (8, 12, 128, 4)),
            ((16, 16384), (8, 16, 192, 6)),
            ((2, 16384), (4, 8, 192, 6)),
            ((32, 65536), (8, 16, 192, 6)),
            ((1, 1024), (2, 4, 48, 2)),
            ((0, 0), (2, 4, 48, 2)),
            ((256, 1_048_576), (8, 16, 192, 6)),
        ];
        for ((cores, ram), expected) in cases {
            assert_eq!(shape(cores, ram), expected, "cores={cores} ram={ram}");
        }
    }

    #[test]
    fn memory_boundaries_switch_rows() {
        assert_eq!(shape(4, 4095), (4, 4, 48, 2));
        assert_eq!(shape(4, 4096), (4, 8, 80, 3));
        assert_eq!(shape(4, 8191), (4, 8, 80, 3));
        assert_eq!(shape(4, 8192), (4, 8, 128, 4));
        assert_eq!(shape(4, 16383), (4, 8, 128, 4));
        assert_eq!(shape(4, 16384), (4, 8, 192, 6));
    }

    #[test]
    fn footer_line_matches_ui_copy() {
        let profile = TuningProfile::from_hardware(&HardwareProfile {
            logical_cpus: 16,
            total_ram_mb: 8192,
        });
        assert_eq!(profile.runtime_workers, 8);
        assert_eq!(profile.peer_limit, 128);
        assert_eq!(
            profile.footer_line(crate::i18n::Language::Russian),
            "Авторежим · 8 потоков · до 128 пиров"
        );
        assert_eq!(
            profile.footer_line(crate::i18n::Language::English),
            "Auto mode · 8 threads · up to 128 peers"
        );
    }
}
