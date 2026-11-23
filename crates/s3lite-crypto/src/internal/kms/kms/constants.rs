use crate::internal::kms::conn::{Conn, DEK, Type};
use crate::internal::kms::context::Context;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use crate::internal::kms::Error;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;
use crate::internal::admin_types;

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
