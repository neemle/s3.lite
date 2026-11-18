//! I/O counters of a drive, from `/sys/dev/block/<major>:<minor>/stat`.
use anyhow::{bail, Result};

/// The counters of one drive (kernel documentation `block/stat.txt`). The flush counters are not filled in: the
/// parser reads the fields every kernel publishes plus the discard fields.
#[derive(Debug, Clone, Default)]
pub struct IOStats {
    pub read_i_os: u64,
    pub read_merges: u64,
    pub read_sectors: u64,
    pub read_ticks: u64,
    pub write_i_os: u64,
    pub write_merges: u64,
    pub write_sectors: u64,
    pub write_ticks: u64,
    pub current_i_os: u64,
    pub total_ticks: u64,
    pub req_ticks: u64,
    pub discard_i_os: u64,
    pub discard_merges: u64,
    pub discard_sectors: u64,
    pub discard_ticks: u64,
    pub flush_i_os: u64,
    pub flush_ticks: u64,
}

impl IOStats {
    /// Parses the line of a `stat` file: 11 counters are guaranteed, the 4 discard counters follow on newer kernels.
    fn parse(line: &str) -> Result<IOStats> {
        let mut counters = line.split_whitespace().map(str::parse::<u64>).collect::<Result<Vec<u64>, _>>()?;
        if counters.len() < 11 {
            bail!("found invalid format: {} counters, at least 11 expected", counters.len());
        }
        // the discard counters count only when all four are there
        counters.truncate(if counters.len() > 14 { 15 } else { 11 });
        counters.resize(15, 0);
        Ok(IOStats {
            read_i_os: counters[0],
            read_merges: counters[1],
            read_sectors: counters[2],
            read_ticks: counters[3],
            write_i_os: counters[4],
            write_merges: counters[5],
            write_sectors: counters[6],
            write_ticks: counters[7],
            current_i_os: counters[8],
            total_ticks: counters[9],
            req_ticks: counters[10],
            discard_i_os: counters[11],
            discard_merges: counters[12],
            discard_sectors: counters[13],
            discard_ticks: counters[14],
            ..IOStats::default()
        })
    }

    /// The counters in the `stat` file `file`.
    fn read(file: &str) -> Result<IOStats> {
        IOStats::parse(std::fs::read_to_string(file)?.lines().next().unwrap_or_default())
    }
}

/// The I/O counters of the drive with the device numbers `major`:`minor`.
pub fn get_drive_stats(major: u32, minor: u32) -> Result<IOStats> {
    IOStats::read(&format!("/sys/dev/block/{major}:{minor}/stat"))
}

#[cfg(test)]
mod tests;
