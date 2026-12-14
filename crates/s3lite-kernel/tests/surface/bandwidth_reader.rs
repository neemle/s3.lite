use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, ReadBuf};
use tokio_util::sync::CancellationToken;
use s3lite_kernel::internal::bucket::bandwidth::{BucketOptions, MonitorReaderOptions, new_monitor, new_monitored_reader};

struct FailingSource;

impl AsyncRead for FailingSource {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::other("source failed")))
    }
}

/// A source that is not ready on its first poll and then yields one byte.
struct StutteringSource {
    stuttered: bool,
}

impl AsyncRead for StutteringSource {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if !self.stuttered {
            self.stuttered = true;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        buffer.put_slice(&[7]);
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn an_unlimited_reader_returns_its_source_bytes_and_a_limited_eof_adds_no_usage() {
    let ctx = CancellationToken::new();
    let monitor = new_monitor(ctx.clone(), 1);
    let options = MonitorReaderOptions { bucket_options: BucketOptions { name: "photos".into(), replication_arn: "arn".into() }, header_size: 0 };
    let mut plain = new_monitored_reader(ctx.clone(), monitor.clone(), Box::new(b"jpeg".as_slice()), options.clone());
    let mut data = Vec::new();
    assert_eq!(tokio::io::AsyncReadExt::read_to_end(&mut plain, &mut data).await.unwrap(), 4);
    assert_eq!(data, b"jpeg");

    monitor.set_bandwidth_limit("photos", "arn", 100);
    let bucket = options.bucket_options.clone();
    let mut eof = new_monitored_reader(ctx.clone(), monitor.clone(), Box::new(tokio::io::empty()), options);
    assert_eq!(tokio::io::AsyncReadExt::read(&mut eof, &mut [0; 4]).await.unwrap(), 0);
    let measured = monitor.buckets_measurement.read()[&bucket].clone();
    assert_eq!(measured.bytes_since_last_window.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(measured.get_exp_moving_avg_bytes_per_second(), 0.0);
    ctx.cancel();
}
