//! PORT OF go-src/cmd/streaming-v4-unsigned.go (283 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::Arc;

use parking_lot::Mutex;
use tokio::io::{AsyncRead, AsyncReadExt, BufReader};

use crate::internal::http as xhttp;
// TODO(port): net/http placeholder
use crate::vendor::net_http as nethttp;

// newUnsignedV4ChunkedReader returns a new s3UnsignedChunkedReader that translates
// the data read from r out of HTTP "chunked" format before returning it.
//
// STREAMING-UNSIGNED-PAYLOAD-TRAILER requests cross the auth boundary here because
// the handler starts consuming the body immediately after this reader is created.
// Header-authenticated requests must therefore be validated before any body bytes
// are read, preserving the security boundary added in #21103, while presigned
// query-string auth is intentionally rejected for this streaming mode.
//
// The s3ChunkedReader returns io.EOF when the final 0-length chunk is read.
// TODO(port): io.ReadCloser -> s3UnsignedChunkedReader needs an AsyncRead adapter around its async Read().
pub async fn newUnsignedV4ChunkedReader(req: &mut nethttp::Request, trailer: bool) -> (Option<Box<s3UnsignedChunkedReader>>, APIErrorCode) {
    // Reject any request that claims presigned auth parameters are in use, even if
    // the query is incomplete, to avoid silently downgrading it into the anonymous path.
    if isRequestPresignedSignatureV4(req) {
        return (None, ErrSignatureVersionNotSupported);
    }
    // Any claimed header credential must pass the complete SigV4 parser. The
    // streaming auth classification does not require the algorithm prefix.
    if req.Header.Get(xhttp::Authorization) != "" {
        let errCode = doesSignatureMatch(unsignedPayloadTrailer, req, &globalSite.read().Region(), serviceS3).await;
        if errCode != ErrNone {
            return (None, errCode);
        }
    }
    if trailer {
        // Discard anything unsigned.
        let mut t = nethttp::Header::default();
        let trailers = req.Header.Values(awsTrailerHeader);
        for key in trailers.iter() {
            t.Add(key, "");
        }
        req.Trailer = Some(Arc::new(std::sync::Mutex::new(t)));
    } else {
        req.Trailer = None;
    }
    let body: Box<dyn AsyncRead + Unpin + Send> = Box::new(std::mem::take(&mut req.Body));
    (
        Some(Box::new(s3UnsignedChunkedReader {
            trailers: req.Trailer.clone(),
            reader: BufReader::new(body),
            buffer: vec![0u8; 64 * 1024],
            offset: 0,
            err: None,
            debug: false,
        })),
        ErrNone,
    )
}

// Represents the overall state that is required for decoding a
// AWS Signature V4 chunked reader.
pub struct s3UnsignedChunkedReader {
    pub reader: BufReader<Box<dyn AsyncRead + Unpin + Send>>,
    pub trailers: Option<Arc<std::sync::Mutex<nethttp::Header>>>, // http.Header is a shared map in Go

    pub buffer: Vec<u8>,
    pub offset: usize,
    pub err: Option<anyhow::Error>,
    pub debug: bool,
}

impl s3UnsignedChunkedReader {
    pub fn Close(&mut self) -> Result<()> {
        match &self.err {
            None => Ok(()),
            Some(e) => Err(OwnedErr(&e)),
        }
    }

    // mustRead reads from input and compares against provided slice.
    async fn mustRead(&mut self, b: &[u8]) -> Result<()> {
        for want in b.iter() {
            let got = match sv4ReadByte(&mut self.reader).await {
                Err(e) if sv4IsEOF(&e) => return Err(sv4IoErrUnexpectedEOF()),
                Err(e) => return Err(e),
                Ok(g) => g,
            };
            if got != *want {
                if self.debug {
                    println!("mustread: want: {:?} got: {:?}", *want as char, got as char);
                }
                return Err(ChunkedError::MalformedEncoding.into());
            }
        }
        Ok(())
    }

    // Read - implements `io.Reader`, which transparently decodes
    // the incoming AWS Signature V4 streaming signature.
    pub async fn Read(&mut self, buf: &mut [u8]) -> (usize, Option<anyhow::Error>) {
        macro_rules! fail {
            ($n:expr, $e:expr) => {{
                self.err = Some($e);
                return ($n, Some(OwnedErr(&self.err.as_ref().unwrap())));
            }};
        }
        let mut n: usize = 0;
        let mut buf: &mut [u8] = buf;
        // First, if there is any unread data, copy it to the client
        // provided buffer.
        if self.offset > 0 {
            let avail = &self.buffer[self.offset..];
            let c = std::cmp::min(buf.len(), avail.len());
            buf[..c].copy_from_slice(&avail[..c]);
            n = c;
            if n == buf.len() {
                self.offset += n;
                return (n, None);
            }
            self.offset = 0;
            buf = &mut buf[n..];
        }
        let mut size: usize = 0;
        loop {
            let b = match sv4ReadByte(&mut self.reader).await {
                Err(e) => fail!(n, sv4EofToUnexpected(e)),
                Ok(b) => b,
            };
            if b == b'\r' {
                // \r\n denotes end of size.
                if let Err(err) = self.mustRead(&[b'\n']).await {
                    fail!(n, err);
                }
                break;
            }

            // Manually deserialize the size since AWS specified
            // the chunk size to be of variable width. In particular,
            // a size of 16 is encoded as `10` while a size of 64 KB
            // is `10000`.
            if b >= b'0' && b <= b'9' {
                size = size << 4 | (b - b'0') as usize;
            } else if b >= b'a' && b <= b'f' {
                size = size << 4 | (b - (b'a' - 10)) as usize;
            } else if b >= b'A' && b <= b'F' {
                size = size << 4 | (b - (b'A' - 10)) as usize;
            } else {
                if self.debug {
                    println!("err size: {}", b as char);
                }
                fail!(n, ChunkedError::MalformedEncoding.into());
            }
            if size > maxChunkSize {
                fail!(n, ChunkedError::ChunkTooBig.into());
            }
        }

        if self.buffer.capacity() < size {
            self.buffer = vec![0u8; size];
        } else {
            self.buffer.resize(size, 0);
        }

        // Now, we read the payload.
        if let Err(e) = sv4ReadFull(&mut self.reader, &mut self.buffer[..]).await {
            // io.EOF && size != 0 -> ErrUnexpectedEOF; EOF with size == 0 is fine
            if !(sv4IsEOF(&e) && size == 0) {
                fail!(n, sv4EofToUnexpected(e));
            }
        }

        // If the chunk size is zero we return io.EOF. As specified by AWS,
        // only the last chunk is zero-sized.
        if self.buffer.len() == 0 {
            if self.debug {
                println!("EOF");
            }
            if self.trailers.is_some() {
                let r = self.readTrailers().await;
                if self.debug {
                    println!("trailer returned: {:?}", r);
                }
                if let Err(err) = r {
                    self.err = Some(err);
                    return (0, Some(OwnedErr(&self.err.as_ref().unwrap())));
                }
            }
            fail!(n, sv4IoEOF());
        }
        // read final terminator.
        if let Err(err) = self.mustRead(&[b'\r', b'\n']).await {
            if !sv4IsEOF(&err) {
                fail!(n, err);
            }
        }

        let c = std::cmp::min(buf.len(), self.buffer.len());
        buf[..c].copy_from_slice(&self.buffer[..c]);
        self.offset = c;
        n += self.offset;
        (n, None)
    }

    // readTrailers will read all trailers and populate cr.trailers with actual values.
    pub async fn readTrailers(&mut self) -> Result<()> {
        let mut valueBuffer: Vec<u8> = Vec::new();
        // Read value
        loop {
            let v = sv4ReadByte(&mut self.reader).await.map_err(sv4EofToUnexpected)?;
            if v != b'\r' {
                if valueBuffer.len() >= maxTrailerSize {
                    return Err(ChunkedError::MalformedEncoding.into());
                }
                valueBuffer.push(v);
                continue;
            }
            // Must end with \r\n\r\n
            let mut tmp = [0u8; 3];
            sv4ReadFull(&mut self.reader, &mut tmp[..]).await.map_err(sv4EofToUnexpected)?;
            if &tmp[..] != &[b'\n', b'\r', b'\n'] {
                if self.debug {
                    println!("got {:?}, want {:?}", String::from_utf8_lossy(&tmp), "\n\r\n");
                }
                return Err(ChunkedError::MalformedEncoding.into());
            }
            break;
        }

        // Parse trailers.
        let trailers = self.trailers.clone().unwrap();
        let mut wantTrailers: std::collections::HashSet<String> = std::collections::HashSet::new();
        for k in trailers.lock().unwrap_or_else(|e| e.into_inner()).keys() {
            wantTrailers.insert(k.to_lowercase());
        }
        let text = String::from_utf8_lossy(&valueBuffer).to_string();
        for l in text.lines() {
            // bufio.Scanner (ScanLines)
            let line = l.trim();
            if line == "" {
                continue;
            }
            // Find first separator.
            let idx = line.as_bytes().iter().position(|c| *c == trailerKVSeparator.as_bytes()[0]);
            let idx = match idx {
                Some(i) if i > 0 && i < line.len() => i,
                _ => {
                    if self.debug {
                        println!("Could not find separator, got {:?}", line);
                    }
                    return Err(ChunkedError::MalformedEncoding.into());
                }
            };
            let key = line[..idx].to_lowercase();
            let value = &line[idx + 1..];
            if !wantTrailers.contains(&key) {
                if self.debug {
                    println!("Unknown key {:?} - expected on of {:?}", key, trailers.lock().unwrap_or_else(|e| e.into_inner()).keys().collect::<Vec<_>>());
                }
                return Err(ChunkedError::MalformedEncoding.into());
            }
            trailers.lock().unwrap_or_else(|e| e.into_inner()).Set(&key, value);
            wantTrailers.remove(&key);
        }

        // Check if we got all we want.
        if wantTrailers.len() > 0 {
            return Err(sv4IoErrUnexpectedEOF());
        }
        Ok(())
    }
}

// io.Reader adapter over the Go-shaped `Read` ((n, err) tuple): data first, the error surfaces on the next call.
#[async_trait::async_trait]
impl crate::vendor::io::Reader for s3UnsignedChunkedReader {
    async fn Read(&mut self, p: &mut [u8]) -> Result<usize> {
        let (n, err) = s3UnsignedChunkedReader::Read(self, p).await;
        match err {
            Some(e) if n == 0 && !sv4IsEOF(&e) => Err(e),
            _ => Ok(n),
        }
    }
}
