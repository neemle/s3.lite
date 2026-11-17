//! PORT OF go-src/internal/mountinfo/mountinfo_linux.go (163 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// go:build linux
use std::io::{BufRead, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

// Number of fields per line in /proc/mounts as per the fstab man page.
pub const expectedNumFieldsPerLine: usize = 6;
// Location of the mount file to use
pub const procMountsPath: &str = "/proc/mounts";

// IsLikelyMountPoint determines if a directory is a mountpoint.
pub fn IsLikelyMountPoint(path: &str) -> bool {
    let Ok(s1) = std::fs::symlink_metadata(path) else {
        return false;
    };

    // A symlink can never be a mount point
    if s1.file_type().is_symlink() {
        return false;
    }

    let trimmed = path.strip_suffix("/").unwrap_or(path);
    let dir = match Path::new(trimmed).parent() {
        Some(p) if p.as_os_str().is_empty() => Path::new("."),
        Some(p) => p,
        None => Path::new(trimmed),
    };
    let Ok(s2) = std::fs::symlink_metadata(dir) else {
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
pub fn CheckCrossDevice(absPaths: &[String]) -> Result<()> {
    checkCrossDevice(absPaths, procMountsPath)
}

// Check cross device is an internal function.
pub fn checkCrossDevice(absPaths: &[String], mountsPath: &str) -> Result<()> {
    let mounts = readProcMounts(mountsPath)?;
    for path in absPaths {
        mounts.checkCrossMounts(path)?;
    }
    Ok(())
}

impl mountInfos {
    // CheckCrossDevice - check if given path has any sub-mounts in the input mounts list.
    pub fn checkCrossMounts(&self, path: &str) -> Result<()> {
        if !Path::new(path).is_absolute() {
            return Err(anyhow!("Invalid argument, path ({}) is expected to be absolute", path));
        }
        let ppath = path.strip_suffix("/").unwrap_or(path).to_string() + "/";
        let crossMounts: Vec<mountInfo> = self.0.iter().filter(|mount| isCrossMount(mount, path, &ppath)).cloned().collect();
        let msg = "Cross-device mounts detected on path ({}) at following locations {}. Export path should not have any sub-mounts, refusing to start.";
        if crossMounts.len() > 0 {
            // if paths didn't match then we do have cross-device mount.
            let list = crossMounts.iter().map(super::mountinfo::mountInfo::String).collect::<Vec<_>>().join(" ");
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
fn isCrossMount(mount: &mountInfo, path: &str, ppath: &str) -> bool {
    let mpath = mount.Path.strip_suffix("/").unwrap_or(&mount.Path).to_string() + "/";
    mpath.starts_with(ppath) && mount.Path != path
}

// readProcMounts reads the given mountFilePath (normally /proc/mounts) and produces a hash
// of the contents.  If the out argument is not nil, this fills it with MountPoint structs.
pub fn readProcMounts(mountFilePath: &str) -> Result<mountInfos> {
    let mut file = std::fs::File::open(mountFilePath)?;
    parseMountFrom(&mut file)
}

pub fn parseMountFrom(file: &mut dyn Read) -> Result<mountInfos> {
    let mut mounts = mountInfos::default();
    let mut scanner = std::io::BufReader::new(file);
    loop {
        let mut line = String::new();
        let n = scanner.read_line(&mut line)?;
        if n == 0 || !line.ends_with('\n') {
            // io.EOF
            break;
        }

        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() != expectedNumFieldsPerLine {
            // ignore incorrect lines.
            continue;
        }

        // Freq should be an integer.
        if let Err(e) = fields[4].parse::<isize>() {
            return Err(e.into());
        }

        // Pass should be an integer.
        if let Err(e) = fields[5].parse::<isize>() {
            return Err(e.into());
        }

        mounts.0.push(mountInfo {
            Device: fields[0].to_string(),
            Path: fields[1].to_string(),
            FSType: fields[2].to_string(),
            Options: fields[3].split(',').map(std::string::ToString::to_string).collect(),
            Freq: fields[4].to_string(),
            Pass: fields[5].to_string(),
        });
    }
    Ok(mounts)
}
