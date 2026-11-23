use std::io::Read;
use tokio::io::{AsyncRead, AsyncWrite};
use crate::adapters::{DareReader, DareWriter};

// ---------------------------------------------------------------------------------------------
// Output-type polymorphism

/// Conversion of the concrete adapter into whatever the caller wants (`Box<dyn Read + Send>`,
/// `Box<dyn AsyncRead + Send + Unpin>`, `Box<dyn AsyncWrite + Send + Unpin>`, the adapter itself, ...).
pub trait FromDare<T> {
    fn from_dare(source: T) -> Self;
}

impl<R> FromDare<DareReader<R>> for DareReader<R> {
    fn from_dare(reader: DareReader<R>) -> Self {
        reader
    }
}

impl<R: Read + Send + 'static> FromDare<DareReader<R>> for Box<dyn Read + Send> {
    fn from_dare(reader: DareReader<R>) -> Self {
        Box::new(reader)
    }
}

impl<R: AsyncRead + Send + Unpin + 'static> FromDare<DareReader<R>> for Box<dyn AsyncRead + Send + Unpin> {
    fn from_dare(reader: DareReader<R>) -> Self {
        Box::new(reader)
    }
}

impl<W: AsyncWrite + Send + Unpin + 'static> FromDare<DareWriter<W>> for Box<dyn AsyncWrite + Send + Unpin> {
    fn from_dare(writer: DareWriter<W>) -> Self {
        Box::new(writer)
    }
}
