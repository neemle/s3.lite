//! The mount table: refuses an export path that has other file systems mounted below it.
use anyhow::{anyhow, bail, Result};
use std::path::Path;

/// Where the kernel publishes the mount table.
const PROC_MOUNTS_PATH: &str = "/proc/mounts";

/// The number of fields of a line of `/proc/mounts` (see fstab(5)).
const FIELDS_PER_LINE: usize = 6;

/// The mount points of a mount table.
struct MountTable {
    mount_points: Vec<String>,
}

impl MountTable {
    /// Parses the text of `/proc/mounts`: a line has `device mount_point type options freq pass`, lines with another
    /// field count are ignored, `freq` and `pass` must be numbers.
    fn parse(text: &str) -> Result<MountTable> {
        let mut mount_points = Vec::new();
        for line in text.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() != FIELDS_PER_LINE {
                continue;
            }
            fields[4].parse::<isize>()?;
            fields[5].parse::<isize>()?;
            mount_points.push(fields[1].to_string());
        }
        Ok(MountTable { mount_points })
    }

    /// Fails when a mount point lies below `path`; `path` must be absolute.
    fn check_cross_mounts(&self, path: &str) -> Result<()> {
        if !Path::new(path).is_absolute() {
            bail!("Invalid argument, path ({path}) is expected to be absolute");
        }
        // The trailing separator keeps `/tmp/fs` from counting as a mount below `/tmp/fsmount`.
        let prefix = format!("{}/", path.strip_suffix('/').unwrap_or(path));
        let cross_mounts: Vec<&str> = self
            .mount_points
            .iter()
            .filter(|mount_point| format!("{}/", mount_point.strip_suffix('/').unwrap_or(mount_point)).starts_with(&prefix) && mount_point.as_str() != path)
            .map(String::as_str)
            .collect();
        if cross_mounts.is_empty() {
            return Ok(());
        }
        Err(anyhow!(
            "Cross-device mounts detected on path ({path}) at following locations [{}]. Export path should not have any sub-mounts, refusing to start.",
            cross_mounts.join(" ")
        ))
    }
}

fn check_against(abs_paths: &[String], mounts_file: &str) -> Result<()> {
    let table = MountTable::parse(&std::fs::read_to_string(mounts_file)?)?;
    abs_paths.iter().try_for_each(|path| table.check_cross_mounts(path))
}

/// Checks that none of the absolute paths has a sub-mount in `/proc/mounts`.
pub fn check_cross_device(abs_paths: &[String]) -> Result<()> {
    check_against(abs_paths, PROC_MOUNTS_PATH)
}

#[cfg(test)]
mod tests;
