//! The rebalance records of the pools: what the msgp wire of each of them carries, and how the one that lives in the
//! configuration store is written, read back, and refused when the file is not a rebalance record.
use super::*;
use crate::*;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_time::Timestamp;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

mod rebalance_record_cases;

fn stamp(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

fn stats() -> RebalanceStats {
    RebalanceStats {
        init_free_space: 400,
        init_capacity: 1000,
        buckets: vec!["media".to_string(), "logs".to_string()],
        rebalanced_buckets: vec!["logs".to_string()],
        bucket: "media".to_string(),
        object: "a/b.mp4".to_string(),
        num_objects: 7,
        num_versions: 9,
        bytes: 1234,
        participating: true,
        info: RebalanceInfo { start_time: stamp(1_700_000_000), end_time: stamp(1_700_000_060), status: REBAL_STOPPED },
    }
}

fn meta() -> RebalanceMeta {
    RebalanceMeta {
        stopped_at: stamp(1_700_000_060),
        id: "rebalance-1".to_string(),
        percent_free_goal: 0.25,
        pool_stats: vec![Some(stats()), None],
    }
}

/// What the store answers to the read of the rebalance document, and what it recorded for a write.
enum Read {
    Absent,
    Body(Vec<u8>),
    Fails,
}

#[derive(Clone, Debug)]
struct RecordedPut {
    bucket: String,
    object: String,
    max_parity: bool,
    body: Vec<u8>,
}

struct Store {
    dirs: SysDirs,
    read: Read,
    puts: Arc<Mutex<Vec<RecordedPut>>>,
}

impl Store {
    fn new(read: Read) -> Store {
        Store { dirs: SysDirs::standard(), read, puts: Arc::default() }
    }

    fn body(&self) -> Option<Vec<u8>> {
        self.puts.lock().unwrap().last().map(|put| put.body.clone())
    }
}

#[async_trait]
impl ObjectIO for Store {
    fn store_sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }

    async fn get_object_n_info(&self, _: &CancellationToken, object: ObjectRef<'_>, request: ReadRequest, _: ObjectOptions) -> anyhow::Result<GetObjectReader> {
        assert_eq!(object.bucket, self.dirs.meta());
        assert_eq!(object.object, REBAL_META_NAME);
        assert!(request.rs.is_none() && request.headers.is_empty());
        match &self.read {
            Read::Absent => Err(ObjectNotFound { bucket: object.bucket.to_string(), object: object.object.to_string(), ..Default::default() }.into()),
            Read::Fails => Err(anyhow::anyhow!("the drives do not answer")),
            Read::Body(body) => Ok(GetObjectReader {
                reader: Box::new(std::io::Cursor::new(body.clone())),
                obj_info: ObjectInfo::default(),
                clean_up_fns: Vec::new(),
                once: std::sync::Once::new(),
            }),
        }
    }

    async fn put_object(&self, _: &CancellationToken, object: ObjectRef<'_>, reader: &mut PutObjReader, options: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        let mut body = Vec::new();
        let mut source = reader.reader.as_ref().expect("the hash reader").as_ref();
        std::io::Read::read_to_end(&mut source, &mut body)?;
        self.puts.lock().unwrap().push(RecordedPut {
            bucket: object.bucket.to_string(),
            object: object.object.to_string(),
            max_parity: options.max_parity,
            body,
        });
        Ok(ObjectInfo::default())
    }
}
