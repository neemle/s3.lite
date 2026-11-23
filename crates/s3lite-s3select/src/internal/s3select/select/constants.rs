use crate::internal::s3select::message::BytesBuffer;
use std::sync::LazyLock;
use crate::internal::{bpool, config};
use crate::pkg::env;

pub(crate) const MAX_RECORD_SIZE: usize = 1 << 20;

// 1 MiB

pub static PARQUET_SUPPORT: LazyLock<bool> = LazyLock::new(|| {
    // func init()
    env::get_value("S3LITE_API_SELECT_PARQUET", config::ENABLE_OFF) == config::ENABLE_ON
});

pub(crate) static BUF_POOL: LazyLock<bpool::Pool<BytesBuffer>> = LazyLock::new(|| bpool::Pool {
    new: Some(Box::new(|| {
        // make a buffer with a reasonable capacity.
        BytesBuffer::with_capacity(MAX_RECORD_SIZE)
    })),
    items: parking_lot::Mutex::new(Vec::new()),
});

pub(crate) static LEGACY_XML_NAME: &str = "SelectObjectContentRequest";
