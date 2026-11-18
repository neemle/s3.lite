//! PORT OF go-src/internal/mountinfo/mountinfo.go (38 lines)
#![warn(unused_must_use)]


// mountInfo - This represents a single line in /proc/mounts.
#[derive(Debug, Clone, Default)]
pub(crate) struct mountInfo {
    pub Path: String,
}

impl mountInfo {
    pub fn String(&self) -> String {
        self.Path.clone()
    }
}

impl std::fmt::Display for mountInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Path)
    }
}

// mountInfos - This represents the entire /proc/mounts.
#[derive(Debug, Clone, Default)]
pub(crate) struct mountInfos(pub Vec<mountInfo>);
