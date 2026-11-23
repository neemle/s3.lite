use crate::prelude::*;
use crate::*;

// What one source drive says about the versions of an object.
pub enum DriveReading {
    // The drive is not reachable, it takes no part in the proof of absence.
    Offline,
    // The versions the drive holds, none when it proves physical absence.
    Readable(Vec<FileInfo>),
    // The drive's metadata cannot be trusted as proof.
    Failed(Error),
}
