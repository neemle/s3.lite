use crate::prelude::Error;

/// bufio.ErrBufferFull / other errors returned by ReadSlice
pub(crate) enum BufioErr {
    ErrBufferFull,
    Other(Error),
}
