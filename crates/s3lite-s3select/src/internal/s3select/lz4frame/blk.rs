use crate::internal::s3select::comperr::CompErr;
use std::io::Read;

// what Read does with the outcome of reading a block
pub(super) enum Blk {
    EndOfStream,
    Err(CompErr),
}

impl From<CompErr> for Blk {
    fn from(error: CompErr) -> Blk {
        Blk::Err(error)
    }
}
