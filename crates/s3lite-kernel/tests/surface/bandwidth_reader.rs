use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio_util::sync::CancellationToken;
use s3lite_kernel::internal::bucket::bandwidth::{BucketOptions, MonitorReaderOptions, MonitoredReader, new_monitor, new_monitored_reader};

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

fn throttled(source: Box<dyn AsyncRead + Send + Unpin>, limit: i64, header_size: isize, ctx: &CancellationToken) -> MonitoredReader {
    let monitor = new_monitor(CancellationToken::new(), 1);
    monitor.set_bandwidth_limit("photos", "arn", limit);
    let bucket_options = BucketOptions { name: "photos".into(), replication_arn: "arn".into() };
    new_monitored_reader(ctx.clone(), monitor, source, MonitorReaderOptions { bucket_options, header_size })
}

#[tokio::test(start_paused = true)]
async fn a_header_larger_than_the_burst_is_paid_off_over_single_byte_reads() {
    let ctx = CancellationToken::new();
    let mut reader = throttled(Box::new(b"jpeg".as_slice()), 10, 25, &ctx);
    let mut buffer = [0; 8];
    assert_eq!(reader.read(&mut buffer).await.unwrap(), 1);
    assert_eq!(reader.opts.header_size, 16);
    assert_eq!(reader.read(&mut buffer).await.unwrap(), 1);
    assert_eq!(reader.opts.header_size, 7);
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).await.unwrap();
    assert_eq!(rest, b"eg");
    assert_eq!(reader.opts.header_size, 0);
}

#[tokio::test(start_paused = true)]
async fn a_read_is_cut_to_the_tokens_that_are_left() {
    let ctx = CancellationToken::new();
    let mut reader = throttled(Box::new(tokio::io::repeat(1)), 1000, 0, &ctx);
    let mut buffer = [0; 600];
    assert_eq!(reader.read(&mut buffer).await.unwrap(), 600);
    let second = reader.read(&mut buffer).await.unwrap();
    assert!((400..=600).contains(&second), "{second}");
}

#[tokio::test]
async fn a_zero_limit_grants_an_empty_read() {
    let ctx = CancellationToken::new();
    let mut reader = throttled(Box::new(b"jpeg".as_slice()), 0, 0, &ctx);
    assert_eq!(reader.read(&mut [0; 0]).await.unwrap(), 0);
}

#[tokio::test(start_paused = true)]
async fn cancelling_the_request_ends_a_waiting_read_and_every_later_one() {
    let ctx = CancellationToken::new();
    let mut reader = throttled(Box::new(tokio::io::repeat(1)), 10, 0, &ctx);
    let mut buffer = [0; 10];
    assert_eq!(reader.read(&mut buffer).await.unwrap(), 10);
    let mut waiting = Box::pin(reader.read(&mut buffer));
    assert!(futures::poll!(waiting.as_mut()).is_pending());
    ctx.cancel();
    assert!(waiting.await.unwrap_err().to_string().contains("context canceled"));
    let later = reader.read(&mut buffer).await.unwrap_err();
    assert!(later.to_string().contains("context canceled"), "{later}");
}

#[tokio::test(start_paused = true)]
async fn a_source_failure_is_reported_again_by_every_later_read() {
    let ctx = CancellationToken::new();
    let mut reader = throttled(Box::new(FailingSource), 100, 0, &ctx);
    for _ in 0..2 {
        let error = reader.read(&mut [0; 4]).await.unwrap_err();
        assert!(error.to_string().contains("source failed"), "{error}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_source_that_is_not_ready_is_polled_again_without_asking_for_more_tokens() {
    let ctx = CancellationToken::new();
    let mut reader = throttled(Box::new(StutteringSource { stuttered: false }), 100, 0, &ctx);
    let mut buffer = [0; 4];
    assert_eq!(reader.read(&mut buffer).await.unwrap(), 1);
    assert_eq!(buffer[0], 7);
}

#[tokio::test(start_paused = true)]
async fn a_reader_in_flight_counts_its_bytes_again_after_the_bucket_was_deleted() {
    let ctx = CancellationToken::new();
    let mut reader = throttled(Box::new(b"jpeg".as_slice()), 100, 0, &ctx);
    let bucket = reader.opts.bucket_options.clone();
    reader.monitor.delete_bucket("photos");
    assert!(!reader.monitor.buckets_measurement.read().contains_key(&bucket));
    assert_eq!(reader.read(&mut [0; 4]).await.unwrap(), 4);
    assert!(reader.monitor.buckets_measurement.read().contains_key(&bucket));
}
