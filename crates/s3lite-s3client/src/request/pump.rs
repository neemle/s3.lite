use bytes::Bytes;
use crate::base::Result;
use crate::signer;
use crate::request::constants::STREAM_CHUNK_SIZE;
use crate::request::http_err::report_eof;
use crate::request::parse_header::read_some;
use crate::request::body_chunk::BodyChunk;

/// Reads the request body from the reader and feeds it, optionally aws-chunked framed, to the sender of the HTTP stack.
pub(super) struct Pump<'a, R> {
    pub(super) reader: &'a mut R,
    pub(super) size: i64,
    pub(super) chunker: Option<signer::StreamingChunker>,
    pub(super) tx: tokio::sync::mpsc::Sender<BodyChunk>,
    pub(super) bucket: String,
    pub(super) object: String,
}

impl<R: tokio::io::AsyncRead + Unpin + Send> Pump<'_, R> {
/// Pumps exactly `size` bytes; returns the number of bytes handed to the sender.
    pub(super) async fn run(mut self) -> Result<i64> {
        let mut total: i64 = 0;
        let chunk = if self.chunker.is_some() { STREAM_CHUNK_SIZE } else { 256 * 1024 };
        let mut buffer = vec![0u8; chunk];
        while total < self.size {
            let want = std::cmp::min(chunk as i64, self.size - total) as usize;
            let got = self.fill(&mut buffer[..want]).await?;
            if got == 0 {
                return Err(report_eof(&self.tx, (self.size, &self.bucket, &self.object), total).await);
            }
            total += got as i64;
            let out = self.frame(&buffer[..got]);
            if self.tx.send(Ok(out)).await.is_err() {
                // Receiver dropped: request finished early (error response).
                return Ok(total);
            }
            if got < want {
                break;
            }
        }
        if total != self.size {
            return Err(report_eof(&self.tx, (self.size, &self.bucket, &self.object), total).await);
        }
        if let Some(chunker) = self.chunker.as_mut() {
            let _ = self.tx.send(Ok(Bytes::from(chunker.chunk(&[])))).await;
        }
        Ok(total)
    }

/// Reads until `dst` is full or the reader ends; a read failure is also reported to the sender.
    async fn fill(&mut self, destination: &mut [u8]) -> Result<usize> {
        let mut got = 0;
        while got < destination.len() {
            match read_some(&mut *self.reader, &mut destination[got..]).await {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(error) => {
                    let message = error.to_string();
                    let _ = self.tx.send(Err(std::io::Error::new(std::io::ErrorKind::Other, message))).await;
                    return Err(error);
                }
            }
        }
        Ok(got)
    }

fn frame(&mut self, data: &[u8]) -> Bytes {
        match self.chunker.as_mut() {
            Some(chunker) => Bytes::from(chunker.chunk(data)),
            None => Bytes::copy_from_slice(data),
        }
    }
}
