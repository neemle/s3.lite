//! PORT OF go-src/internal/mountinfo/mountinfo_linux.go (163 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// go:build linux
use std::io::{BufRead, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

// Number of fields per line in /proc/mounts as per the fstab man page.
pub(crate) const EXPECTED_NUM_FIELDS_PER_LINE: usize = 6;
// Location of the mount file to use
pub(crate) const PROC_MOUNTS_PATH: &str = "/proc/mounts";

// IsLikelyMountPoint determines if a directory is a mountpoint.
pub fn is_likely_mount_point(path: &str) -> bool {
    let Ok(s1) = std::fs::symlink_metadata(path) else {
        return false;
    };

    // A symlink can never be a mount point
    if s1.file_type().is_symlink() {
        return false;
    }

    let trimmed = path.strip_suffix("/").unwrap_or(path);
    let directory = match Path::new(trimmed).parent() {
        Some(path) if path.as_os_str().is_empty() => Path::new("."),
        Some(path) => path,
        None => Path::new(trimmed),
    };
    let Ok(s2) = std::fs::symlink_metadata(directory) else {
        return false;
    };

    // If the directory has a different device as parent, then it is a mountpoint.
    let (ss1, ss2) = (&s1, &s2);
    // path/.. on a different device as path
    ss1.dev() != ss2.dev() ||
        // path/.. is the same i-node as path - this check is for bind mounts.
        ss1.ino() == ss2.ino()
}

// CheckCrossDevice - check if any list of paths has any sub-mounts at /proc/mounts.
pub fn check_cross_device(abs_paths: &[String]) -> Result<()> {
    check_cross_device_in_mounts(abs_paths, PROC_MOUNTS_PATH)
}

// Check cross device is an internal function.
pub(crate) fn check_cross_device_in_mounts(abs_paths: &[String], mounts_path: &str) -> Result<()> {
    let mounts = read_proc_mounts(mounts_path)?;
    for path in abs_paths {
        mounts.check_cross_mounts(path)?;
    }
    Ok(())
}

impl MountInfos {
    // CheckCrossDevice - check if given path has any sub-mounts in the input mounts list.
    pub(crate) fn check_cross_mounts(&self, path: &str) -> Result<()> {
        if !Path::new(path).is_absolute() {
            return Err(anyhow!("Invalid argument, path ({}) is expected to be absolute", path));
        }
        let ppath = path.strip_suffix("/").unwrap_or(path).to_string() + "/";
        let cross_mounts: Vec<MountInfo> = self.0.iter().filter(|mount| is_cross_mount(mount, path, &ppath)).cloned().collect();
        let _msg = "Cross-device mounts detected on path ({}) at following locations {}. Export path should not have any sub-mounts, refusing to start.";
        if cross_mounts.len() > 0 {
            // if paths didn't match then we do have cross-device mount.
            let list = cross_mounts.iter().map(super::mountinfo::MountInfo::string).collect::<Vec<_>>().join(" ");
            return Err(anyhow!("Cross-device mounts detected on path ({}) at following locations [{}]. Export path should not have any sub-mounts, refusing to start.", path, list));
        }
        Ok(())
    }
}

// Whether `mount` lies below `path` (`ppath` is `path` with exactly one trailing separator).
// Add a separator to indicate that this is a proper mount-point.
// This is to avoid a situation where prefix is '/tmp/fsmount'
// and mount path is /tmp/fs. In such a scenario we need to check for
// `/tmp/fs/` to be a common prefix amount other mounts.
// If the mount point has a common prefix, mount.Path matching `path` exactly means no error;
// otherwise it is a cross-device mount.
fn is_cross_mount(mount: &MountInfo, path: &str, ppath: &str) -> bool {
    let mpath = mount.path.strip_suffix("/").unwrap_or(&mount.path).to_string() + "/";
    mpath.starts_with(ppath) && mount.path != path
}

// readProcMounts reads the given mountFilePath (normally /proc/mounts) and produces a hash
// of the contents.  If the out argument is not nil, this fills it with MountPoint structs.
pub(crate) fn read_proc_mounts(mount_file_path: &str) -> Result<MountInfos> {
    let mut file = std::fs::File::open(mount_file_path)?;
    parse_mount_from(&mut file)
}

pub(crate) fn parse_mount_from(file: &mut dyn Read) -> Result<MountInfos> {
    let mut mounts = MountInfos::default();
    let mut scanner = std::io::BufReader::new(file);
    loop {
        let mut line = String::new();
        let n = scanner.read_line(&mut line)?;
        if n == 0 || !line.ends_with('\n') {
            // io.EOF
            break;
        }

        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() != EXPECTED_NUM_FIELDS_PER_LINE {
            // ignore incorrect lines.
            continue;
        }

        // Freq should be an integer.
        if let Err(error) = fields[4].parse::<isize>() {
            return Err(error.into());
        }

        // Pass should be an integer.
        if let Err(error) = fields[5].parse::<isize>() {
            return Err(error.into());
        }

        mounts.0.push(MountInfo {
            path: fields[1].to_string(),
        });
    }
    Ok(mounts)
}
