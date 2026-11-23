use std::time::Duration;
use std::sync::LazyLock;

pub(crate) static DEFAULT_LATENCY_BUCKETS: LazyLock<Vec<Duration>> = LazyLock::new(|| {
    vec![
        Duration::from_millis(10),
        Duration::from_millis(50),
        Duration::from_millis(100),
        Duration::from_millis(250),
        Duration::from_millis(500),
        Duration::from_millis(1000), // 1s
        Duration::from_millis(1500),
        Duration::from_millis(3000),
        Duration::from_millis(5000),
        Duration::from_millis(10000), // 10s
    ]
});
