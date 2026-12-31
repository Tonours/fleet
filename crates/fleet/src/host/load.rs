//! What this machine has left for one more thread. Linux only: a system
//! without `meminfo` and `pressure` answers an error, never a guess.

use std::fs;
use std::path::Path;

use crate::peer::native::disk_free;

#[derive(Debug, Clone, PartialEq)]
pub struct Load {
    pub cpus: u64,
    pub memory_available_mb: u64,
    /// The share of the last minute, in percent, when a task waited for memory.
    pub memory_pressure: f64,
    pub disk_free_mb: u64,
}

/// `proc` is `/proc`; `data` is the folder whose disk the threads fill.
pub fn read(proc: &Path, data: &Path) -> Result<Load, String> {
    let cpus = std::thread::available_parallelism()
        .map_err(|error| format!("cannot count the CPUs: {error}"))?;
    Ok(Load {
        cpus: cpus.get() as u64,
        memory_available_mb: field(&proc.join("meminfo"), available_mb)?,
        memory_pressure: field(&proc.join("pressure/memory"), some_avg60)?,
        disk_free_mb: disk_free(data)
            .map_err(|error| format!("cannot read the free disk of {}: {error}", data.display()))?
            / (1024 * 1024),
    })
}

fn field<T>(path: &Path, parse: fn(&str) -> Option<T>) -> Result<T, String> {
    let shown = path.display();
    let text = fs::read_to_string(path).map_err(|error| format!("cannot read {shown}: {error}"))?;
    parse(&text).ok_or_else(|| format!("{shown} has an unexpected form"))
}

fn available_mb(meminfo: &str) -> Option<u64> {
    let value = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let kb: u64 = value.strip_suffix("kB")?.trim().parse().ok()?;
    Some(kb / 1024)
}

fn some_avg60(pressure: &str) -> Option<f64> {
    pressure
        .lines()
        .find_map(|line| line.strip_prefix("some "))?
        .split(' ')
        .find_map(|part| part.strip_prefix("avg60="))?
        .parse()
        .ok()
        .filter(|share: &f64| share.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = "MemTotal:       32771600 kB\nMemFree:         4912384 kB\nMemAvailable:    9122836 kB\nBuffers:            1234 kB\n";
    const PRESSURE: &str = "some avg10=0.47 avg60=5.94 avg300=0.69 total=4057758478\nfull avg10=0.43 avg60=0.68 avg300=0.45 total=2573398573\n";

    fn proc(meminfo: Option<&str>, pressure: Option<&str>) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("pressure")).unwrap();
        for (file, text) in [("meminfo", meminfo), ("pressure/memory", pressure)] {
            if let Some(text) = text {
                fs::write(root.path().join(file), text).unwrap();
            }
        }
        root
    }

    // it: reads the available memory, the share of the last minute and the free disk
    #[test]
    fn reads_the_available_memory_the_share_of_the_last_minute_and_the_free_disk() {
        let root = proc(Some(MEMINFO), Some(PRESSURE));
        let load = read(root.path(), root.path()).unwrap();
        assert_eq!(load.memory_available_mb, 8909);
        assert_eq!(load.memory_pressure, 5.94);
        assert!(load.cpus >= 1);
        assert!(load.disk_free_mb > 0);
    }

    // it: answers an error, never a zero, for a reading it cannot make
    #[test]
    fn answers_an_error_never_a_zero_for_a_reading_it_cannot_make() {
        let old_kernel = MEMINFO.replace("MemAvailable", "MemOther");
        let full_only = PRESSURE.replace("some ", "any ");
        for (meminfo, pressure, file) in [
            (None, Some(PRESSURE), "meminfo"),
            (Some(old_kernel.as_str()), Some(PRESSURE), "meminfo"),
            (Some("MemAvailable: many kB\n"), Some(PRESSURE), "meminfo"),
            (Some(MEMINFO), None, "pressure/memory"),
            (Some(MEMINFO), Some(full_only.as_str()), "pressure/memory"),
            (Some(MEMINFO), Some("some avg60=NaN\n"), "pressure/memory"),
        ] {
            let root = proc(meminfo, pressure);
            let error = read(root.path(), root.path()).unwrap_err();
            assert!(error.contains(file), "{error}");
        }
        let root = proc(Some(MEMINFO), Some(PRESSURE));
        let error = read(root.path(), &root.path().join("gone")).unwrap_err();
        assert!(error.contains("free disk"), "{error}");
    }
}
