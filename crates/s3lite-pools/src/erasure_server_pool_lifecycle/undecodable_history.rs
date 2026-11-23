use crate::prelude::*;

// undecodableHistory is the refusal of objectVersions when too many drives
// could not be read and the metadata of some of them did not decode. It
// wraps the read quorum error and carries the IDs of the versions that the
// drives that decoded hold, nullVersionID for the null version. A drive
// whose metadata does not decode does not come back by itself: a heal
// rewrites it from a quorum. A purge queues one of each version before it
// refuses the key, as deleteAllDrives does for a drive it checks.
#[derive(Debug)]
pub struct UndecodableHistory {
    pub ids: Vec<String>,
    pub err: Error,
}

impl std::fmt::Display for UndecodableHistory {
    // func (e undecodableHistory) Error() string
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: the metadata of a drive did not decode", self.err)
    }
}

impl std::error::Error for UndecodableHistory {
    // func (e undecodableHistory) Unwrap() error { return e.err }
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.err.as_ref())
    }
}
