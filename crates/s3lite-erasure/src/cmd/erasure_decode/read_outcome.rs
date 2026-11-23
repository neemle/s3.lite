use crate::prelude::Error;

pub(super) enum ReadOutcome {
    // the reader is nil (a drive that is not there)
    NoReader,
    Failed(Error),
    Read(usize),
}
