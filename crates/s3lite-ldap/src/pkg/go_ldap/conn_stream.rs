use std::io::{Read, Write};
use std::net::TcpStream;

/// ConnStream - the transport below a Conn: plain TCP or TLS over TCP.
pub(super) enum ConnStream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl ConnStream {
pub(super) fn tcp(&self) -> &TcpStream {
        match self {
            ConnStream::Plain(stream) => stream,
            ConnStream::Tls(stream) => &stream.sock,
        }
    }
}

impl Read for ConnStream {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self {
            ConnStream::Plain(stream) => stream.read(buffer),
            ConnStream::Tls(stream) => stream.read(buffer),
        }
    }
}

impl Write for ConnStream {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        match self {
            ConnStream::Plain(stream) => stream.write(buffer),
            ConnStream::Tls(stream) => stream.write(buffer),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            ConnStream::Plain(stream) => stream.flush(),
            ConnStream::Tls(stream) => stream.flush(),
        }
    }
}
