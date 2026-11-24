use crate::prelude::Result;
use std::io::Read;
use crate::internal::ioutil::IoCloser;

/// http.NoBody
pub(crate) struct NoBody;

impl Read for NoBody {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Ok(0)
    }
}

impl IoCloser for NoBody {
    fn close(&mut self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
