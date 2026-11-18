use std::io::{Read, Write};
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use super::*;

impl DecCore {
    pub(super) fn new(cfg: &Config) -> std::result::Result<DecCore, SioError> {
        cfg.validate()?;
        Ok(DecCore {
            cfg_min: cfg.min_version(),
            cfg_max: cfg.max_version(),
            ciphers: cfg.cipher_suites(),
            key: cfg.key.clone(),
            aeads: [None, None],
            seq: cfg.sequence_number,
            version: 0,
            ref_nonce: None,
            saw_package: false,
            finalized: false,
            pending: Vec::new(),
            out: Vec::new(),
            out_pos: 0,
            input_done: false,
            failed: false,
        })
    }

    pub(super) fn aead(&mut self, cipher: u8) -> std::result::Result<&AEAD, SioError> {
        if !self.ciphers.contains(&cipher) {
            return Err(ERR_UNSUPPORTED_CIPHER);
        }
        let index = cipher as usize;
        if index > 1 {
            return Err(ERR_UNSUPPORTED_CIPHER);
        }
        if self.aeads[index].is_none() {
            self.aeads[index] = Some(AEAD::new(cipher, &self.key)?);
        }
        Ok(self.aeads[index].as_ref().unwrap())
    }

    /// Decrypts as many complete packages from `pending` as possible.
    pub(super) fn produce(&mut self) -> std::result::Result<(), SioError> {
        loop {
            match self.decrypt_next_package() {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                Err(error) => {
                    self.failed = true;
                    return Err(error);
                }
            }
        }
    }

    /// Decrypts the first package of `pending` into `out`; `false` when it is not complete yet (or nothing is pending).
    fn decrypt_next_package(&mut self) -> std::result::Result<bool, SioError> {
        let Some((version, payload, total)) = self.pending_package()? else {
            return Ok(false);
        };
        let mut header = [0u8; HEADER_SIZE];
        header.copy_from_slice(&self.pending[..HEADER_SIZE]);
        let (nonce, is_final) = self.package_nonce(version, &header, payload)?;
        let ct: Vec<u8> = self.pending[HEADER_SIZE..total].to_vec();
        let plain = self.aead(header[1])?.open(&nonce, &header[0..4], &ct)?;
        self.out.extend_from_slice(&plain);
        self.pending.drain(..total);
        self.seq = self.seq.wrapping_add(1);
        self.saw_package = true;
        self.version = version;
        if is_final {
            self.finalized = true;
        }
        Ok(true)
    }

    /// The version, payload size and total size of the first package of `pending`; `None` when it is not complete yet
    /// (or nothing is pending).
    fn pending_package(&self) -> std::result::Result<Option<(u8, usize, usize)>, SioError> {
        if self.pending.is_empty() {
            return Ok(None);
        }
        if self.finalized {
            return Err(ERR_UNEXPECTED_DATA);
        }
        if self.pending.len() < HEADER_SIZE {
            return Ok(None);
        }
        let version = self.pending[0];
        if (version != VERSION10 && version != VERSION20) || version < self.cfg_min || version > self.cfg_max {
            return Err(ERR_UNSUPPORTED_VERSION);
        }
        let payload = u16::from_le_bytes([self.pending[2], self.pending[3]]) as usize + 1;
        let total = HEADER_SIZE + payload + TAG_SIZE;
        Ok((self.pending.len() >= total).then_some((version, payload, total)))
    }

    /// The AEAD nonce of the package with `header` and whether it is the final one; checks the package's place in the stream.
    fn package_nonce(&mut self, version: u8, header: &[u8; HEADER_SIZE], payload: usize) -> std::result::Result<([u8; 12], bool), SioError> {
        let mut nonce = [0u8; 12];
        nonce.copy_from_slice(&header[4..16]);
        if version != VERSION20 {
            let seq = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
            if seq != self.seq {
                return Err(ERR_PACKAGE_OUT_OF_ORDER);
            }
            return Ok((nonce, false));
        }
        // DARE 2.0: random 12 byte value (top bit of byte 4 = final flag) with the sequence number XOR-ed
        // into its last four bytes; all packages of a stream carry the same value apart from the flag.
        let is_final = header[4] & FINAL_FLAG != 0;
        let mut ref_nonce = match self.ref_nonce {
            Some(value) => value,
            None => {
                self.ref_nonce = Some(nonce);
                nonce
            }
        };
        if is_final {
            ref_nonce[0] |= FINAL_FLAG;
        }
        if ref_nonce != nonce {
            return Err(ERR_PACKAGE_OUT_OF_ORDER);
        }
        if !is_final && payload != MAX_PAYLOAD_SIZE {
            return Err(ERR_PAYLOAD_TOO_SHORT);
        }
        let n = u32::from_le_bytes([nonce[8], nonce[9], nonce[10], nonce[11]]) ^ self.seq;
        nonce[8..12].copy_from_slice(&n.to_le_bytes());
        Ok((nonce, is_final))
    }

    pub(super) fn feed(&mut self, data: &[u8]) -> std::result::Result<(), SioError> {
        self.pending.extend_from_slice(data);
        self.produce()
    }

    pub(super) fn finish(&mut self) -> std::result::Result<(), SioError> {
        self.input_done = true;
        self.produce()?;
        if !self.pending.is_empty() {
            self.failed = true;
            return Err(ERR_UNEXPECTED_EOF);
        }
        if self.saw_package && self.version == VERSION20 && !self.finalized {
            // truncated stream: the final package is missing.
            self.failed = true;
            return Err(ERR_UNEXPECTED_EOF);
        }
        Ok(())
    }

    pub(super) fn available(&self) -> &[u8] {
        &self.out[self.out_pos..]
    }

    pub(super) fn consume(&mut self, n: usize) {
        self.out_pos += n;
        if self.out_pos >= self.out.len() {
            self.out.clear();
            self.out_pos = 0;
        }
    }

    pub(super) fn drained(&self) -> bool {
        self.out_pos >= self.out.len()
    }
}

pub(super) enum Core {
    Enc(EncCore),
    Dec(DecCore),
}

impl Core {
    pub(super) fn available(&self) -> &[u8] {
        match self {
            Core::Enc(encryptor) => encryptor.available(),
            Core::Dec(decryptor) => decryptor.available(),
        }
    }
    pub(super) fn consume(&mut self, n: usize) {
        match self {
            Core::Enc(encryptor) => encryptor.consume(n),
            Core::Dec(decryptor) => decryptor.consume(n),
        }
    }
    pub(super) fn drained(&self) -> bool {
        match self {
            Core::Enc(encryptor) => encryptor.drained(),
            Core::Dec(decryptor) => decryptor.drained(),
        }
    }
    pub(super) fn feed(&mut self, data: &[u8]) -> std::result::Result<(), SioError> {
        match self {
            Core::Enc(encryptor) => {
                encryptor.feed(data);
                Ok(())
            }
            Core::Dec(decryptor) => decryptor.feed(data),
        }
    }
    pub(super) fn finish(&mut self) -> std::result::Result<(), SioError> {
        match self {
            Core::Enc(encryptor) => {
                encryptor.finish();
                Ok(())
            }
            Core::Dec(decryptor) => decryptor.finish(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Reader adapter (EncryptReader / DecryptReader)

/// DareReader transforms everything read from `src` (encrypting or decrypting depending on how it was built).
pub struct DareReader<R> {
    pub(super) src: R,
    pub(super) core: Core,
    pub(super) src_done: bool,
    pub(super) err: Option<SioError>,
    pub(super) buf: Vec<u8>,
}

impl<R> DareReader<R> {
    pub(super) fn new(source: R, core: Core) -> DareReader<R> {
        DareReader { src: source, core, src_done: false, err: None, buf: vec![0u8; 32 * 1024] }
    }

    pub(super) fn copy_out(&mut self, destination: &mut [u8]) -> usize {
        let avail = self.core.available();
        let n = std::cmp::min(avail.len(), destination.len());
        destination[..n].copy_from_slice(&avail[..n]);
        self.core.consume(n);
        n
    }

    /// Moves what the core has produced into `dst`.
    pub(super) fn copy_out_buf(&mut self, destination: &mut ReadBuf<'_>) {
        let avail = self.core.available();
        let n = std::cmp::min(avail.len(), destination.remaining());
        destination.put_slice(&avail[..n]);
        self.core.consume(n);
    }

    /// Hands the `n` bytes now in `buf` to the core; `n == 0` means the source has ended.
    pub(super) fn absorb(&mut self, n: usize) {
        let res = if n == 0 {
            self.src_done = true;
            self.core.finish()
        } else {
            self.core.feed(&self.buf[..n])
        };
        if let Err(error) = res {
            self.err = Some(error);
        }
    }
}

impl<R: Read> Read for DareReader<R> {
    fn read(&mut self, destination: &mut [u8]) -> std::io::Result<usize> {
        if destination.is_empty() {
            return Ok(0);
        }
        loop {
            if !self.core.drained() {
                return Ok(self.copy_out(destination));
            }
            if let Some(error) = self.err {
                return Err(io_err(error));
            }
            if self.src_done {
                return Ok(0);
            }
            let n = self.src.read(&mut self.buf)?;
            self.absorb(n);
        }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for DareReader<R> {
    fn poll_read(self: Pin<&mut Self>, context: &mut TaskContext<'_>, destination: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        loop {
            if !this.core.drained() {
                this.copy_out_buf(destination);
                return Poll::Ready(Ok(()));
            }
            if let Some(error) = this.err {
                return Poll::Ready(Err(io_err(error)));
            }
            if this.src_done {
                return Poll::Ready(Ok(()));
            }
            let mut rb = ReadBuf::new(&mut this.buf);
            match Pin::new(&mut this.src).poll_read(context, &mut rb) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Ready(Ok(())) => {
                    let n = rb.filled().len();
                    this.absorb(n);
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
    pub(super) fn new(destination: W, core: Core) -> DareWriter<W> {
        DareWriter { dst: destination, core, closed: false }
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
    pub fn close(&mut self) -> std::io::Result<()> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        self.core.finish().map_err(io_err)?;
        self.drain()?;
        self.dst.flush()
    }
}

impl<W: Write> Write for DareWriter<W> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if self.closed {
            return Err(std::io::Error::other("sio: write on closed writer"));
        }
        self.core.feed(buffer).map_err(io_err)?;
        self.drain()?;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.drain()?;
        self.dst.flush()
    }
}

impl<W: AsyncWrite + Unpin> DareWriter<W> {
    pub(super) fn poll_drain(&mut self, context: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        while !self.core.drained() {
            let result = {
                let avail = self.core.available();
                Pin::new(&mut self.dst).poll_write(context, avail)
            };
            match result {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Ready(Ok(0)) => return Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "failed to write"))),
                Poll::Ready(Ok(n)) => self.core.consume(n),
            }
        }
        Poll::Ready(Ok(()))
    }
}

impl<W: AsyncWrite + Unpin> AsyncWrite for DareWriter<W> {
    fn poll_write(self: Pin<&mut Self>, context: &mut TaskContext<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        if this.closed {
            return Poll::Ready(Err(std::io::Error::other("sio: write on closed writer")));
        }
        match this.poll_drain(context) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
            Poll::Ready(Ok(())) => {}
        }
        if let Err(error) = this.core.feed(buffer) {
            return Poll::Ready(Err(io_err(error)));
        }
        Poll::Ready(Ok(buffer.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        match this.poll_drain(context) {
            Poll::Ready(Ok(())) => Pin::new(&mut this.dst).poll_flush(context),
            other => other,
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        if !this.closed {
            this.closed = true;
            if let Err(error) = this.core.finish() {
                return Poll::Ready(Err(io_err(error)));
            }
        }
        match this.poll_drain(context) {
            Poll::Ready(Ok(())) => Pin::new(&mut this.dst).poll_shutdown(context),
            other => other,
        }
    }
}
