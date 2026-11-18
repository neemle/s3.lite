//! PORT OF go-src/internal/mountinfo/mountinfo.go (38 lines)
#![warn(unused_must_use)]


// mountInfo - This represents a single line in /proc/mounts.
#[derive(Debug, Clone, Default)]
pub(crate) struct MountInfo {
    pub path: String,
}

impl MountInfo {
    pub fn string(&self) -> String {
        self.path.clone()
    }
}

impl std::fmt::Display for MountInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.path)
    }
}

// mountInfos - This represents the entire /proc/mounts.
#[derive(Debug, Clone, Default)]
pub(crate) struct MountInfos(pub Vec<MountInfo>);
