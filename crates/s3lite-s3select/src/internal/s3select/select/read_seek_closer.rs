use crate::internal::ioutil::IoCloser;
use std::io::Read;

// ================
// Helpers
// ================

/// A seekable input that is closed explicitly (the object of a select request).
pub trait ReadSeekCloser: Read + std::io::Seek + IoCloser + Send {}

impl<T: Read + std::io::Seek + IoCloser + Send + ?Sized> ReadSeekCloser for T {}
