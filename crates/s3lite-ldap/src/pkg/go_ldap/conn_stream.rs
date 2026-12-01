use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::Duration;

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;

trait SocketIo: Read + Write + Send + Sync {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    fn shutdown(&self) -> io::Result<()>;
}

pub(super) struct SocketOperations<S> {
    set_read_timeout: fn(&S, Option<Duration>) -> io::Result<()>,
    set_write_timeout: fn(&S, Option<Duration>) -> io::Result<()>,
    shutdown: fn(&S, Shutdown) -> io::Result<()>,
}

pub(super) const TCP_OPERATIONS: SocketOperations<TcpStream> = SocketOperations {
    set_read_timeout: TcpStream::set_read_timeout,
    set_write_timeout: TcpStream::set_write_timeout,
    shutdown: TcpStream::shutdown,
};

pub(super) struct Socket(Box<dyn SocketIo>);

impl Socket {
    pub(super) fn new<S: Read + Write + Send + Sync + 'static>(stream: S, operations: SocketOperations<S>) -> Self {
        Self(Box::new(StreamSocket { stream, operations }))
    }

    pub(super) fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(timeout)
    }

    pub(super) fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(timeout)
    }

    pub(super) fn shutdown(&self) -> io::Result<()> {
        self.0.shutdown()
    }

    #[cfg(test)]
    pub(super) fn in_memory(stream: impl Read + Write + Send + Sync + 'static) -> Self {
        Self::new(stream, SocketOperations {
            set_read_timeout: |_, _| Ok(()),
            set_write_timeout: |_, _| Ok(()),
            shutdown: |_, _| Ok(()),
        })
    }
}

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Write for Socket {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

struct StreamSocket<S> {
    stream: S,
    operations: SocketOperations<S>,
}

impl<S: Read> Read for StreamSocket<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buffer)
    }
}

impl<S: Write> Write for StreamSocket<S> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.stream.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

impl<S: Read + Write + Send + Sync> SocketIo for StreamSocket<S> {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        (self.operations.set_read_timeout)(&self.stream, timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        (self.operations.set_write_timeout)(&self.stream, timeout)
    }

    fn shutdown(&self) -> io::Result<()> {
        (self.operations.shutdown)(&self.stream, Shutdown::Both)
    }
}

/// ConnStream - the transport below a Conn: plain or TLS.
pub(super) enum ConnStream {
    Plain(Socket),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, Socket>>),
}

impl ConnStream {
    pub(super) fn socket(&self) -> &Socket {
        match self {
            Self::Plain(stream) => stream,
            Self::Tls(stream) => &stream.sock,
        }
    }

    pub(super) fn into_socket(self) -> Socket {
        match self {
            Self::Plain(stream) => stream,
            Self::Tls(stream) => stream.sock,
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
