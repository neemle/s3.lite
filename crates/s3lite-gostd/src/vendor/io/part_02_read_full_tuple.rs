use crate::prelude::*;
use super::*;
use tokio::io::{AsyncRead, AsyncReadExt};

/// io.Copy from an `AsyncRead` into an `io::Writer` (`Ok(0)` from the reader is the end).
pub async fn Copy<W: Writer + ?Sized, R: AsyncRead + Unpin + ?Sized>(dst: &mut W, src: &mut R) -> Result<i64> {
    let mut buf = vec![0u8; 32 * 1024];
    CopyBuffer(dst, src, &mut buf).await
}

/// io.CopyBuffer
pub async fn CopyBuffer<W: Writer + ?Sized, R: AsyncRead + Unpin + ?Sized>(dst: &mut W, src: &mut R, buf: &mut [u8]) -> Result<i64> {
    let mut written: i64 = 0;
    loop {
        let nr = match src.read(buf).await? {
            0 => return Ok(written),
            n => n,
        };
        let nw = dst.Write(&buf[..nr]).await?;
        if nw > 0 {
            written += nw as i64;
        }
        if nr != nw {
            return Err(Error::new(s3lite_errkit::short_write()));
        }
    }
}

/// io.CopyN -> (written, err); err == None only when exactly n bytes were copied.
pub async fn CopyN<W: Writer + ?Sized, R: AsyncRead + Unpin + ?Sized>(dst: &mut W, src: &mut R, n: i64) -> (i64, Option<Error>) {
    let mut lr = (&mut *src).take(n.max(0) as u64);
    let written = match Copy(dst, &mut lr).await {
        Ok(w) => w,
        Err(e) => return (n - lr.limit() as i64, Some(e)),
    };
    if written == n {
        return (n, None);
    }
    // src stopped early
    (written, Some(Error::new(s3lite_errkit::StreamEnd)))
}
