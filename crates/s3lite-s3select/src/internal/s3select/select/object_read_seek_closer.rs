use crate::prelude::Result;
use crate::internal::ioutil::{IoCloser, IoReadCloser};
use std::io::Read;
use crate::internal::s3select::select::ObjectSegmentReaderFn;

/// ObjectReadSeekCloser implements ReadSeekCloser interface for reading objects.
/// It uses a function that returns a io.ReadCloser for the object.
pub struct ObjectReadSeekCloser {
    pub segment_reader: ObjectSegmentReaderFn,

    pub size: i64, // actual object size regardless of compression/encryption
    pub offset: i64,
    pub reader: Option<Box<dyn IoReadCloser + Send>>,

    // reader can be closed idempotently multiple times
    pub closer_once: std::sync::Once,
    // Error storing reader.Close()
    pub closer_err: Option<s3lite_errkit::Shared>,
}

impl std::io::Seek for ObjectReadSeekCloser {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        let invalid = |message: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, message.to_string());
        self.offset = match pos {
            std::io::SeekFrom::Start(offset) => offset as i64,
            std::io::SeekFrom::Current(offset) => self.offset + offset,
            std::io::SeekFrom::End(offset) => self.size + offset,
        };
        if self.offset < 0 {
            return Err(invalid("seek to invalid negative offset"));
        }
        if self.offset >= self.size {
            return Err(invalid("seek past end of object"));
        }
        if let Some(mut reader) = self.reader.take() {
            let _ = reader.close();
        }
        Ok(self.offset as u64)
    }
}

/// Read call to implement io.Reader
impl Read for ObjectReadSeekCloser {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let rsc = self;
        if rsc.reader.is_none() {
            match (rsc.segment_reader)(rsc.offset) {
                Ok(reader) => rsc.reader = Some(reader),
                Err(err) => return Err(std::io::Error::new(std::io::ErrorKind::Other, err.to_string())),
            }
        }
        rsc.reader.as_mut().unwrap().read(buffer)
    }
}

/// Close call to implement io.Closer. Calling Read/Seek after Close reopens the
/// object for reading and a subsequent Close call is required to ensure
/// resources are freed.
impl IoCloser for ObjectReadSeekCloser {
    fn close(&mut self) -> Result<()> {
        let rsc = self;
        let reader = &mut rsc.reader;
        let closer_err = &mut rsc.closer_err;
        rsc.closer_once.call_once(|| {
            if let Some(mut reader) = reader.take() {
                *closer_err = reader.close().err().map(s3lite_errkit::Shared::new);
            }
        });
        match &rsc.closer_err {
            None => Ok(()),
            Some(error) => Err(error.error()),
        }
    }
}
