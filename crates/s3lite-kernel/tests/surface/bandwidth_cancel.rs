use s3lite_kernel::internal::bucket::bandwidth::{BucketOptions, MonitorReaderOptions, new_monitored_reader};
use s3lite_kernel::internal::bucket::bandwidth::monitor::new_monitor;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn a_canceled_replication_read_leaves_the_source_unread_even_with_tokens_available() {
    let shutdown = CancellationToken::new();
    let monitor = new_monitor(shutdown.clone(), 1);
    let bucket = BucketOptions { name: "photos".into(), replication_arn: "remote-target".into() };
    monitor.set_bandwidth_limit(&bucket.name, &bucket.replication_arn, 1024);

    let request = CancellationToken::new();
    let options = MonitorReaderOptions { bucket_options: bucket, header_size: 0 };
    let mut reader = new_monitored_reader(request.clone(), monitor, Box::new(b"object".as_slice()), options);
    request.cancel();

    let result = reader.read(&mut [0; 6]).await;
    shutdown.cancel();
    assert_eq!(result.unwrap_err().to_string(), "context canceled");
    let mut unread = Vec::new();
    reader.inner.read_to_end(&mut unread).await.unwrap();
    assert_eq!(unread, b"object");
}
