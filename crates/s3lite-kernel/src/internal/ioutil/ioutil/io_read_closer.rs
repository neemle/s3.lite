use std::io::Read;
use s3lite_rt::io::IoCloser;

// IoReadCloser - io.ReadCloser
pub trait IoReadCloser: Read + IoCloser {}

impl<T: Read + IoCloser + ?Sized> IoReadCloser for T {}
