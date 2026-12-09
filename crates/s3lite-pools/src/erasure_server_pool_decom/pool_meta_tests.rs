//! The record of pool decommission: which run a restart resumes, how one is started, finished, failed and cancelled,
//! what its queue of buckets holds, and which pool.bin the node refuses as corrupt.
use super::constants::{POOL_META_FORMAT, POOL_META_NAME, POOL_META_VERSION, POOL_META_VERSION_V1};
use crate::erasure_server_pool::pool_fixture_tests::*;
use super::pool_meta::PoolMeta;
use crate::*;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_time::Timestamp;
use std::task::Poll;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

mod decommission_record_cases;

fn header() -> Vec<u8> {
    let mut data = vec![0u8; 4];
    data[0..2].copy_from_slice(&POOL_META_FORMAT.to_le_bytes());
    data[2..4].copy_from_slice(&(POOL_META_VERSION as u16).to_le_bytes());
    data
}

fn running() -> PoolDecommissionInfo {
    PoolDecommissionInfo { start_time: Timestamp::from_secs_nanos(1_700_000_000, 0), start_size: 400, current_size: 300, total_size: 1_000, ..Default::default() }
}

fn pool(cmd_line: &str, decommission: Option<PoolDecommissionInfo>) -> PoolStatus {
    PoolStatus { cmd_line: cmd_line.to_string(), decommission, ..Default::default() }
}

fn record(pools: Vec<PoolStatus>) -> PoolMeta {
    PoolMeta { version: POOL_META_VERSION_V1, pools, dont_save: true }
}

fn bucket(name: &str, prefix: &str) -> DecomBucketInfo {
    DecomBucketInfo { name: name.to_string(), prefix: prefix.to_string() }
}

/// A body that starts and then fails, as a read does when the drives lose the record under it.
struct BrokenBody(Option<anyhow::Error>);

impl tokio::io::AsyncRead for BrokenBody {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &mut tokio::io::ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(s3lite_errkit::Shared::into_io(self.0.take().expect("the body is read once"))))
    }
}

/// A store whose record opens and then fails with `failure` while it is being read.
struct FailingStore {
    dirs: SysDirs,
    failure: std::sync::Mutex<Option<anyhow::Error>>,
}

#[async_trait]
impl ObjectIO for FailingStore {
    fn store_sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }

    async fn get_object_n_info(&self, _: &CancellationToken, object: ObjectRef<'_>, _: ReadRequest, _: ObjectOptions) -> anyhow::Result<GetObjectReader> {
        assert_eq!((object.bucket, object.object), (self.dirs.meta(), POOL_META_NAME));
        let failure = self.failure.lock().unwrap().take().expect("the record is read once");
        Ok(GetObjectReader { reader: Box::new(BrokenBody(Some(failure))), obj_info: ObjectInfo::default(), clean_up_fns: Vec::new(), once: std::sync::Once::new() })
    }

    async fn put_object(&self, _: &CancellationToken, _: ObjectRef<'_>, _: &mut PutObjReader, _: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        panic!("a load writes nothing")
    }
}

fn failing_store(failure: anyhow::Error) -> FailingStore {
    FailingStore { dirs: SysDirs::standard(), failure: std::sync::Mutex::new(Some(failure)) }
}
