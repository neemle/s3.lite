use std::io::{Read, Write};
use std::net::TcpStream;

#[cfg(test)]
pub(super) trait TestStream: Read + Write + Send + Sync {}

#[cfg(test)]
impl<T: Read + Write + Send + Sync> TestStream for T {}

/// ConnStream - the transport below a Conn: plain TCP or TLS over TCP.
pub(super) enum ConnStream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
    #[cfg(test)]
    Test(Box<dyn TestStream>),
}

impl ConnStream {
pub(super) fn tcp(&self) -> Option<&TcpStream> {
        match self {
            ConnStream::Plain(stream) => Some(stream),
            ConnStream::Tls(stream) => Some(&stream.sock),
            #[cfg(test)]
            ConnStream::Test(_) => None,
        }
    }
}

impl Read for ConnStream {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self {
            ConnStream::Plain(stream) => stream.read(buffer),
            ConnStream::Tls(stream) => stream.read(buffer),
            #[cfg(test)]
            ConnStream::Test(stream) => stream.read(buffer),
        }
    }
}

impl Write for ConnStream {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        match self {
            ConnStream::Plain(stream) => stream.write(buffer),
            ConnStream::Tls(stream) => stream.write(buffer),
            #[cfg(test)]
            ConnStream::Test(stream) => stream.write(buffer),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            ConnStream::Plain(stream) => stream.flush(),
            ConnStream::Tls(stream) => stream.flush(),
            #[cfg(test)]
            ConnStream::Test(stream) => stream.flush(),
        }
    }
}
