use std::io::{Read, Write};
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use super::*;

impl DecCore {
    pub(super) fn new(cfg: &Config) -> std::result::Result<DecCore, SioError> {
        cfg.validate()?;
        Ok(DecCore {
            cfg_min: cfg.minVersion(),
            cfg_max: cfg.maxVersion(),
            ciphers: cfg.cipherSuites(),
            key: cfg.Key.clone(),
            aeads: [None, None],
            seq: cfg.SequenceNumber,
            version: 0,
            refNonce: None,
            sawPackage: false,
            finalized: false,
            pending: Vec::new(),
            out: Vec::new(),
            outPos: 0,
            inputDone: false,
            failed: false,
        })
    }

    pub(super) fn aead(&mut self, cipher: u8) -> std::result::Result<&AEAD, SioError> {
        if !self.ciphers.contains(&cipher) {
            return Err(ErrUnsupportedCipher);
        }
        let idx = cipher as usize;
        if idx > 1 {
            return Err(ErrUnsupportedCipher);
        }
        if self.aeads[idx].is_none() {
            self.aeads[idx] = Some(AEAD::new(cipher, &self.key)?);
        }
        Ok(self.aeads[idx].as_ref().unwrap())
    }

    /// Decrypts as many complete packages from `pending` as possible.
    pub(super) fn produce(&mut self) -> std::result::Result<(), SioError> {
        loop {
            if self.pending.is_empty() {
                break;
            }
            if self.finalized {
                self.failed = true;
                return Err(ErrUnexpectedData);
            }
            if self.pending.len() < headerSize {
                break;
            }
            let version = self.pending[0];
            if (version != Version10 && version != Version20) || version < self.cfg_min || version > self.cfg_max {
                self.failed = true;
                return Err(ErrUnsupportedVersion);
            }
            let payload = u16::from_le_bytes([self.pending[2], self.pending[3]]) as usize + 1;
            let total = headerSize + payload + tagSize;
            if self.pending.len() < total {
                break;
            }
            let mut header = [0u8; headerSize];
            header.copy_from_slice(&self.pending[..headerSize]);
            let cipher = header[1];
            let mut isFinal = false;
            let mut nonce = [0u8; 12];
            nonce.copy_from_slice(&header[4..16]);
            if version == Version20 {
                // DARE 2.0: random 12 byte value (top bit of byte 4 = final flag) with the sequence number XOR-ed
                // into its last four bytes; all packages of a stream carry the same value apart from the flag.
                isFinal = header[4] & finalFlag != 0;
                let mut refNonce = match self.refNonce {
                    Some(r) => r,
                    None => {
                        self.refNonce = Some(nonce);
                        nonce
                    }
                };
                if isFinal {
                    refNonce[0] |= finalFlag;
                }
                if refNonce != nonce {
                    self.failed = true;
                    return Err(ErrPackageOutOfOrder);
                }
                if !isFinal && payload != maxPayloadSize {
                    self.failed = true;
                    return Err(ErrPayloadTooShort);
                }
                let n = u32::from_le_bytes([nonce[8], nonce[9], nonce[10], nonce[11]]) ^ self.seq;
                nonce[8..12].copy_from_slice(&n.to_le_bytes());
            } else {
                let seq = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
                if seq != self.seq {
                    self.failed = true;
                    return Err(ErrPackageOutOfOrder);
                }
            }
            let ct: Vec<u8> = self.pending[headerSize..total].to_vec();
            let plain = match self.aead(cipher) {
                Ok(a) => a.open(&nonce, &header[0..4], &ct),
                Err(e) => Err(e),
            };
            let plain = match plain {
                Ok(p) => p,
                Err(e) => {
                    self.failed = true;
                    return Err(e);
                }
            };
            self.out.extend_from_slice(&plain);
            self.pending.drain(..total);
            self.seq = self.seq.wrapping_add(1);
            self.sawPackage = true;
            self.version = version;
            if isFinal {
                self.finalized = true;
            }
        }
        Ok(())
    }

    pub(super) fn feed(&mut self, data: &[u8]) -> std::result::Result<(), SioError> {
        self.pending.extend_from_slice(data);
        self.produce()
    }

    pub(super) fn finish(&mut self) -> std::result::Result<(), SioError> {
        self.inputDone = true;
        self.produce()?;
        if !self.pending.is_empty() {
            self.failed = true;
            return Err(ErrUnexpectedEOF);
        }
        if self.sawPackage && self.version == Version20 && !self.finalized {
            // truncated stream: the final package is missing.
            self.failed = true;
            return Err(ErrUnexpectedEOF);
        }
        Ok(())
    }

    pub(super) fn available(&self) -> &[u8] {
        &self.out[self.outPos..]
    }

    pub(super) fn consume(&mut self, n: usize) {
        self.outPos += n;
        if self.outPos >= self.out.len() {
            self.out.clear();
            self.outPos = 0;
        }
    }

    pub(super) fn drained(&self) -> bool {
        self.outPos >= self.out.len()
    }
}

pub(super) enum Core {
    Enc(EncCore),
    Dec(DecCore),
}

impl Core {
    pub(super) fn available(&self) -> &[u8] {
        match self {
            Core::Enc(c) => c.available(),
            Core::Dec(c) => c.available(),
        }
    }
    pub(super) fn consume(&mut self, n: usize) {
        match self {
            Core::Enc(c) => c.consume(n),
            Core::Dec(c) => c.consume(n),
        }
    }
    pub(super) fn drained(&self) -> bool {
        match self {
            Core::Enc(c) => c.drained(),
            Core::Dec(c) => c.drained(),
        }
    }
    pub(super) fn feed(&mut self, data: &[u8]) -> std::result::Result<(), SioError> {
        match self {
            Core::Enc(c) => {
                c.feed(data);
                Ok(())
            }
            Core::Dec(c) => c.feed(data),
        }
    }
    pub(super) fn finish(&mut self) -> std::result::Result<(), SioError> {
        match self {
            Core::Enc(c) => {
                c.finish();
                Ok(())
            }
            Core::Dec(c) => c.finish(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Reader adapter (EncryptReader / DecryptReader)

/// DareReader transforms everything read from `src` (encrypting or decrypting depending on how it was built).
pub struct DareReader<R> {
    pub(super) src: R,
    pub(super) core: Core,
    pub(super) srcDone: bool,
    pub(super) err: Option<SioError>,
    pub(super) buf: Vec<u8>,
}

impl<R> DareReader<R> {
    pub(super) fn new(src: R, core: Core) -> DareReader<R> {
        DareReader { src, core, srcDone: false, err: None, buf: vec![0u8; 32 * 1024] }
    }

    pub(super) fn copy_out(&mut self, dst: &mut [u8]) -> usize {
        let avail = self.core.available();
        let n = std::cmp::min(avail.len(), dst.len());
        dst[..n].copy_from_slice(&avail[..n]);
        self.core.consume(n);
        n
    }
}

impl<R: Read> Read for DareReader<R> {
    fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
        if dst.is_empty() {
            return Ok(0);
        }
        loop {
            if !self.core.drained() {
                return Ok(self.copy_out(dst));
            }
            if let Some(e) = self.err {
                return Err(ioErr(e));
            }
            if self.srcDone {
                return Ok(0);
            }
            let n = self.src.read(&mut self.buf)?;
            if n == 0 {
                self.srcDone = true;
                if let Err(e) = self.core.finish() {
                    self.err = Some(e);
                }
            } else if let Err(e) = self.core.feed(&self.buf[..n]) {
                self.err = Some(e);
            }
        }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for DareReader<R> {
    fn poll_read(self: Pin<&mut Self>, cx: &mut TaskContext<'_>, dst: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        loop {
            if !this.core.drained() {
                let avail = this.core.available();
                let n = std::cmp::min(avail.len(), dst.remaining());
                dst.put_slice(&avail[..n]);
                this.core.consume(n);
                return Poll::Ready(Ok(()));
            }
            if let Some(e) = this.err {
                return Poll::Ready(Err(ioErr(e)));
            }
            if this.srcDone {
                return Poll::Ready(Ok(()));
            }
            let mut rb = ReadBuf::new(&mut this.buf);
            match Pin::new(&mut this.src).poll_read(cx, &mut rb) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(())) => {
                    let n = rb.filled().len();
                    if n == 0 {
                        this.srcDone = true;
                        if let Err(e) = this.core.finish() {
                            this.err = Some(e);
                        }
                    } else {
                        let data = this.buf[..n].to_vec();
                        if let Err(e) = this.core.feed(&data) {
                            this.err = Some(e);
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Writer adapter (EncryptWriter / DecryptWriter)

/// DareWriter transforms everything written to it and forwards the result to `dst`.
/// Call `Close()` (sync) or `shutdown().await` (async) to finish the stream.
pub struct DareWriter<W> {
    pub(super) dst: W,
    pub(super) core: Core,
    pub(super) closed: bool,
}

impl<W> DareWriter<W> {
    pub(super) fn new(dst: W, core: Core) -> DareWriter<W> {
        DareWriter { dst, core, closed: false }
    }

    /// Into the wrapped writer.
    pub fn into_inner(self) -> W {
        self.dst
    }
}

impl<W: Write> DareWriter<W> {
    pub(super) fn drain(&mut self) -> std::io::Result<()> {
        while !self.core.drained() {
            let n = {
                let avail = self.core.available();
                self.dst.write(avail)?
            };
            if n == 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "failed to write"));
            }
            self.core.consume(n);
        }
        Ok(())
    }

    /// Close finishes the stream: it flushes the final package and verifies completeness (decryption).
    pub fn Close(&mut self) -> std::io::Result<()> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        self.core.finish().map_err(ioErr)?;
        self.drain()?;
        self.dst.flush()
    }
}

impl<W: Write> Write for DareWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.closed {
            return Err(std::io::Error::other("sio: write on closed writer"));
        }
        self.core.feed(buf).map_err(ioErr)?;
        self.drain()?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.drain()?;
        self.dst.flush()
    }
}

impl<W: AsyncWrite + Unpin> DareWriter<W> {
    pub(super) fn poll_drain(&mut self, cx: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        while !self.core.drained() {
            let r = {
                let avail = self.core.available();
                Pin::new(&mut self.dst).poll_write(cx, avail)
            };
            match r {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(0)) => return Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "failed to write"))),
                Poll::Ready(Ok(n)) => self.core.consume(n),
            }
        }
        Poll::Ready(Ok(()))
    }
}

impl<W: AsyncWrite + Unpin> AsyncWrite for DareWriter<W> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut TaskContext<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        if this.closed {
            return Poll::Ready(Err(std::io::Error::other("sio: write on closed writer")));
        }
        match this.poll_drain(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
            Poll::Ready(Ok(())) => {}
        }
        if let Err(e) = this.core.feed(buf) {
            return Poll::Ready(Err(ioErr(e)));
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        match this.poll_drain(cx) {
            Poll::Ready(Ok(())) => Pin::new(&mut this.dst).poll_flush(cx),
            other => other,
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        if !this.closed {
            this.closed = true;
            if let Err(e) = this.core.finish() {
                return Poll::Ready(Err(ioErr(e)));
            }
        }
        match this.poll_drain(cx) {
            Poll::Ready(Ok(())) => Pin::new(&mut this.dst).poll_shutdown(cx),
            other => other,
        }
    }
}
