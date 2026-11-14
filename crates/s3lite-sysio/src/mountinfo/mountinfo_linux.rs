//! PORT OF go-src/internal/mountinfo/mountinfo_linux.go (163 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// go:build linux
#[cfg(unix)]
use std::io::{BufRead, Read};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(unix)]
use std::path::Path;

// Number of fields per line in /proc/mounts as per the fstab man page.
#[cfg(unix)]
pub const expectedNumFieldsPerLine: usize = 6;
// Location of the mount file to use
#[cfg(unix)]
pub const procMountsPath: &str = "/proc/mounts";

// IsLikelyMountPoint determines if a directory is a mountpoint.
#[cfg(unix)]
pub fn IsLikelyMountPoint(path: &str) -> bool {
    let s1 = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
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
    let s2 = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(_) => return false,
    };

    // If the directory has a different device as parent, then it is a mountpoint.
    let (ss1, ss2) = (&s1, &s2);
    // path/.. on a different device as path
    ss1.dev() != ss2.dev() ||
        // path/.. is the same i-node as path - this check is for bind mounts.
        ss1.ino() == ss2.ino()
}

// CheckCrossDevice - check if any list of paths has any sub-mounts at /proc/mounts.
#[cfg(unix)]
pub fn CheckCrossDevice(absPaths: &[String]) -> Result<()> {
    checkCrossDevice(absPaths, procMountsPath)
}

// Check cross device is an internal function.
#[cfg(unix)]
pub fn checkCrossDevice(absPaths: &[String], mountsPath: &str) -> Result<()> {
    let mounts = readProcMounts(mountsPath)?;
    for path in absPaths {
        mounts.checkCrossMounts(path)?;
    }
    Ok(())
}

#[cfg(unix)]
impl mountInfos {
    // CheckCrossDevice - check if given path has any sub-mounts in the input mounts list.
    pub fn checkCrossMounts(&self, path: &str) -> Result<()> {
        if !Path::new(path).is_absolute() {
            return Err(anyhow!("Invalid argument, path ({}) is expected to be absolute", path));
        }
        let mut crossMounts: Vec<mountInfo> = Vec::new();
        for mount in self.0.iter() {
            // Add a separator to indicate that this is a proper mount-point.
            // This is to avoid a situation where prefix is '/tmp/fsmount'
            // and mount path is /tmp/fs. In such a scenario we need to check for
            // `/tmp/fs/` to be a common prefix amount other mounts.
            let mpath = mount.Path.strip_suffix("/").unwrap_or(&mount.Path).to_string() + "/";
            let ppath = path.strip_suffix("/").unwrap_or(path).to_string() + "/";
            if mpath.starts_with(&ppath) {
                // At this point if the mount point has a common prefix two conditions can happen.
                // - mount.Path matches exact with `path` means we can proceed no error here.
                // - mount.Path doesn't match (means cross-device mount), should error out.
                if mount.Path != path {
                    crossMounts.push(mount.clone());
                }
            }
        }
        let msg = "Cross-device mounts detected on path ({}) at following locations {}. Export path should not have any sub-mounts, refusing to start.";
        if crossMounts.len() > 0 {
            // if paths didn't match then we do have cross-device mount.
            let list = crossMounts.iter().map(|m| m.String()).collect::<Vec<_>>().join(" ");
            return Err(anyhow!("Cross-device mounts detected on path ({}) at following locations [{}]. Export path should not have any sub-mounts, refusing to start.", path, list));
        }
        Ok(())
    }
}

// readProcMounts reads the given mountFilePath (normally /proc/mounts) and produces a hash
// of the contents.  If the out argument is not nil, this fills it with MountPoint structs.
#[cfg(unix)]
pub fn readProcMounts(mountFilePath: &str) -> Result<mountInfos> {
    let mut file = std::fs::File::open(mountFilePath)?;
    parseMountFrom(&mut file)
}

#[cfg(unix)]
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
            Options: fields[3].split(',').map(|s| s.to_string()).collect(),
            Freq: fields[4].to_string(),
            Pass: fields[5].to_string(),
        });
    }
    Ok(mounts)
}
