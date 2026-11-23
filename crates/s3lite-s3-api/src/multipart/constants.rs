use std::sync::LazyLock;
use std::time::Duration;

/// How long a completion may take before the reply switches to keep-alive whitespace (the headers of the reply are then
/// already gone: the version id and SSE headers of a slow completion are not sent, see the s3s gap note). The smoke suite
/// lowers it with `S3LITE_COMPLETE_KEEPALIVE_AFTER_MS` to exercise the keep-alive reply.
pub(super) static FAST_COMPLETION: LazyLock<Duration> = LazyLock::new(|| {
    let ms = std::env::var("S3LITE_COMPLETE_KEEPALIVE_AFTER_MS").ok().and_then(|text| text.parse::<u64>().ok());
    Duration::from_millis(ms.unwrap_or(2000))
});
