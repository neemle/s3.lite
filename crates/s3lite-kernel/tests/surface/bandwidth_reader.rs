use s3lite_kernel::internal::bucket::bandwidth::{BucketOptions, BucketThrottle, MonitorReaderOptions, MonitoredReader, new_monitor, new_monitored_reader, throttle};

struct FailingSource;

impl AsyncRead for FailingSource {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::other("source failed")))
    }
}

fn throttled_reader(limit: i64, header_size: isize, source: Box<dyn AsyncRead + Send + Unpin>, ctx: CancellationToken) -> (MonitoredReader, Arc<parking_lot::RwLock<BucketThrottle>>) {
    let monitor = new_monitor(CancellationToken::new(), 1);
    monitor.set_bandwidth_limit("bucket", "arn", limit);
    let options = MonitorReaderOptions { bucket_options: BucketOptions { name: "bucket".into(), replication_arn: "arn".into() }, header_size };
    let reader = new_monitored_reader(ctx, monitor, source, options);
    let throttle = reader.throttle.clone().unwrap();
    (reader, throttle)
}

#[tokio::test]
async fn the_budget_spends_the_header_first_and_never_more_than_the_burst_or_what_is_left() {
    let (mut reader, throttle) = throttled_reader(100, 0, Box::new(tokio::io::empty()), CancellationToken::new());
    let limiter = throttle.read().limiter.clone();

    assert_eq!(reader.budget(&limiter, 40), (40, 40), "without a header every wanted byte costs a token");
    limiter.wait_n(&CancellationToken::new(), 40).await.unwrap();
    assert_eq!(reader.budget(&limiter, 1000), (60, 60), "the tokens left cap the request");

    reader.opts.header_size = 10;
    let fresh = new_limiter_with_all_tokens(100);
    assert_eq!(reader.budget(&fresh, 1000), (90, 100), "a header that fits is paid before the payload");
    assert_eq!(reader.opts.header_size, 0);

    reader.opts.header_size = 250;
    assert_eq!(reader.budget(&fresh, 1000), (1, 100), "a header larger than the burst is paid in pieces");
    assert_eq!(reader.opts.header_size, 151);
}

fn new_limiter_with_all_tokens(burst: i64) -> rate::Limiter {
    rate::new_limiter(burst as f64, burst)
}

#[tokio::test]
async fn a_failing_source_fails_this_read_and_every_later_one() {
    let (mut reader, _) = throttled_reader(1_000_000, 0, Box::new(FailingSource), CancellationToken::new());
    let mut buffer = [0u8; 8];
    assert_eq!(tokio::io::AsyncReadExt::read(&mut reader, &mut buffer).await.unwrap_err().to_string(), "source failed");
    assert!(tokio::io::AsyncReadExt::read(&mut reader, &mut buffer).await.is_err(), "the failure is remembered");
}

#[tokio::test]
async fn a_read_that_waits_for_tokens_fails_when_the_request_is_canceled() {
    let ctx = CancellationToken::new();
    let (mut reader, _) = throttled_reader(10, 0, Box::new(std::io::Cursor::new(vec![0u8; 100])), ctx.clone());
    let mut buffer = [0u8; 10];
    tokio::io::AsyncReadExt::read_exact(&mut reader, &mut buffer).await.unwrap();
    ctx.cancel();
    assert_eq!(tokio::io::AsyncReadExt::read(&mut reader, &mut buffer).await.unwrap_err().to_string(), "context canceled");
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
async fn a_source_that_is_not_ready_keeps_the_read_in_its_phase_until_it_is() {
    let (mut reader, _) = throttled_reader(1_000_000, 0, Box::new(StutteringSource { stuttered: false }), CancellationToken::new());
    let mut buffer = [0u8; 8];
    assert_eq!(tokio::io::AsyncReadExt::read(&mut reader, &mut buffer).await.unwrap(), 1);
    assert_eq!(buffer[0], 7);
}

#[tokio::test]
async fn a_read_waits_for_the_tokens_it_needs() {
    let (mut reader, _) = throttled_reader(100, 0, Box::new(std::io::Cursor::new(vec![1u8; 200])), CancellationToken::new());
    let mut buffer = [0u8; 100];
    tokio::io::AsyncReadExt::read_exact(&mut reader, &mut buffer).await.unwrap();
    let start = std::time::Instant::now();
    assert_eq!(tokio::io::AsyncReadExt::read(&mut reader, &mut buffer[..5]).await.unwrap(), 5);
    assert!(start.elapsed() >= Duration::from_millis(30), "five more bytes need a twentieth of a second of tokens");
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
