//! PORT OF go-src/cmd/metrics-v3-system-memory.go (65 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::{
    MEM_AVAILABLE, MEM_BUFFERS, MEM_CACHE, MEM_FREE, MEM_SHARED, MEM_TOTAL, MEM_USED,
    MEM_USED_PERC, MetricDescriptor,
};
use crate::new_gauge_md;
use std::sync::LazyLock;


pub(crate) static MEM_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_TOTAL, "Total memory on the node", &[]));
pub(crate) static MEM_USED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_USED, "Used memory on the node", &[]));
pub(crate) static MEM_USED_PERC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_USED_PERC, "Used memory percentage on the node", &[]));
pub(crate) static MEM_FREE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_FREE, "Free memory on the node", &[]));
pub(crate) static MEM_BUFFERS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_BUFFERS, "Buffers memory on the node", &[]));
pub(crate) static MEM_CACHE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_CACHE, "Cache memory on the node", &[]));
pub(crate) static MEM_SHARED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_SHARED, "Shared memory on the node", &[]));
pub(crate) static MEM_AVAILABLE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_AVAILABLE, "Available memory on the node", &[]));

