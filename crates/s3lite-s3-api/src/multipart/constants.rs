use std::sync::LazyLock;
use std::time::Duration;

/// How long a completion may take before the reply switches to keep-alive whitespace (the headers of the reply are then
/// already gone: the version id and SSE headers of a slow completion are not sent, see the s3s gap note). The smoke suite
/// lowers it with `S3LITE_COMPLETE_KEEPALIVE_AFTER_MS` to exercise the keep-alive reply.
pub(super) static FAST_COMPLETION: LazyLock<Duration> = LazyLock::new(|| keepalive_after(std::env::var("S3LITE_COMPLETE_KEEPALIVE_AFTER_MS").ok().as_deref()));

/// The time a completion may take before the keep-alive reply: the setting in milliseconds, else two seconds.
fn keepalive_after(setting: Option<&str>) -> Duration {
    Duration::from_millis(setting.and_then(|text| text.parse::<u64>().ok()).unwrap_or(2000))
}

#[cfg(test)]
mod tests;
