use s3lite_rt::io::IoCloser;
use crate::internal::ioutil::ioutil::IoWriter;

// IoWriteCloser - io.WriteCloser
pub trait IoWriteCloser: IoWriter + IoCloser {}

impl<T: IoWriter + IoCloser + ?Sized> IoWriteCloser for T {}
