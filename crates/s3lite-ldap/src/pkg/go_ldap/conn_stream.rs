use std::io::{Read, Write};
use std::net::TcpStream;

#[cfg(test)]
pub(super) trait TestStream: Read + Write + Send + Sync {}

#[cfg(test)]
impl<T: Read + Write + Send + Sync> TestStream for T {}

pub(super) enum Socket {
    Tcp(TcpStream),
    #[cfg(test)]
    InMemory(Box<dyn TestStream>),
}

impl Socket {
    pub(super) fn tcp(&self) -> Option<&TcpStream> {
        match self {
            Self::Tcp(stream) => Some(stream),
            #[cfg(test)]
            Self::InMemory(_) => None,
        }
    }
}

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.read(buffer),
            #[cfg(test)]
            Self::InMemory(stream) => stream.read(buffer),
        }
    }
}

impl Write for Socket {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.write(buffer),
            #[cfg(test)]
            Self::InMemory(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Tcp(stream) => stream.flush(),
            #[cfg(test)]
            Self::InMemory(stream) => stream.flush(),
        }
    }
}

/// ConnStream - the transport below a Conn: plain or TLS.
pub(super) enum ConnStream {
    Plain(Socket),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, Socket>>),
}

impl ConnStream {
    pub(super) fn tcp(&self) -> Option<&TcpStream> {
        match self {
            Self::Plain(stream) => stream.tcp(),
            Self::Tls(stream) => stream.sock.tcp(),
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
