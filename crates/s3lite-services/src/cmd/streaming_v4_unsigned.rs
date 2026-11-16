//! PORT OF go-src/cmd/streaming-v4-unsigned.go (283 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::Arc;

use parking_lot::Mutex;
use bytes::Bytes;
use s3lite_errkit::Shared;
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
pub async fn newUnsignedV4ChunkedReader(req: &mut nethttp::Request, trailer: bool) -> (Option<Box<dyn AsyncRead + Send + Unpin>>, APIErrorCode) {
    // Reject any request that claims presigned auth parameters are in use, even if
    // the query is incomplete, to avoid silently downgrading it into the anonymous path.
    if isRequestPresignedSignatureV4(req) {
        return (None, ErrSignatureVersionNotSupported);
    }
    // Any claimed header credential must pass the complete SigV4 parser. The
    // streaming auth classification does not require the algorithm prefix.
    if req.Header.Get(xhttp::Authorization) != "" {
        let errCode = doesSignatureMatch(unsignedPayloadTrailer, req, &app().cfg.site.read().Region(), serviceS3).await;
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
        Some(s3UnsignedChunkedReader {
            trailers: req.Trailer.clone(),
            reader: BufReader::new(body),
            err: None,
            finished: false,
            debug: false,
        }.into_async_read()),
        ErrNone,
    )
}

// Represents the overall state that is required for decoding a
// AWS Signature V4 chunked reader.
pub struct s3UnsignedChunkedReader {
    pub reader: BufReader<Box<dyn AsyncRead + Unpin + Send>>,
    pub trailers: Option<Arc<std::sync::Mutex<nethttp::Header>>>, // http.Header is a shared map in Go

    pub err: Option<Shared>, // the failure that ended the stream
    pub finished: bool,      // the final zero-length chunk was read
    pub debug: bool,
}

impl s3UnsignedChunkedReader {
    pub fn Close(&mut self) -> Result<()> {
        match &self.err {
            None => Ok(()),
            Some(e) => Err(e.error()),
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

    /// The payload of the next chunk, `None` after the final zero-length chunk (and its trailers). A failure is
    /// remembered: every later call fails the same way.
    pub async fn next_chunk(&mut self) -> Result<Option<Bytes>> {
        if let Some(e) = &self.err {
            return Err(e.error());
        }
        if self.finished {
            return Ok(None);
        }
        match self.read_chunk().await {
            Ok(None) => {
                self.finished = true;
                Ok(None)
            }
            Ok(chunk) => Ok(chunk),
            Err(err) => {
                let shared = Shared::new(err);
                let out = shared.error();
                self.err = Some(shared);
                Err(out)
            }
        }
    }

    async fn read_chunk(&mut self) -> Result<Option<Bytes>> {
        let mut size: usize = 0;
        loop {
            let b = match sv4ReadByte(&mut self.reader).await {
                Err(e) => return Err(sv4EofToUnexpected(e)),
                Ok(b) => b,
            };
            if b == b'\r' {
                // \r\n denotes end of size.
                if let Err(err) = self.mustRead(&[b'\n']).await {
                    return Err(err);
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
                return Err(ChunkedError::MalformedEncoding.into());
            }
            if size > maxChunkSize {
                return Err(ChunkedError::ChunkTooBig.into());
            }
        }

        // Now, we read the payload.
        let mut payload = vec![0u8; size];
        if let Err(e) = sv4ReadFull(&mut self.reader, &mut payload[..]).await {
            // io.EOF && size != 0 -> ErrUnexpectedEOF; EOF with size == 0 is fine
            if !(sv4IsEOF(&e) && size == 0) {
                return Err(sv4EofToUnexpected(e));
            }
        }

        // If the chunk size is zero we return io.EOF. As specified by AWS,
        // only the last chunk is zero-sized.
        if payload.is_empty() {
            if self.debug {
                println!("EOF");
            }
            if self.trailers.is_some() {
                let r = self.readTrailers().await;
                if self.debug {
                    println!("trailer returned: {:?}", r);
                }
                r?;
            }
            return Ok(None);
        }
        // read final terminator.
        if let Err(err) = self.mustRead(&[b'\r', b'\n']).await {
            if !sv4IsEOF(&err) {
                return Err(err);
            }
        }

        Ok(Some(Bytes::from(payload)))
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

impl s3UnsignedChunkedReader {
    /// The decoded body as an `AsyncRead`.
    pub fn into_async_read(self) -> Box<dyn AsyncRead + Send + Unpin> {
        chunk_reader(self, |mut d| async move {
            let r = d.next_chunk().await;
            (d, r)
        })
    }
}
