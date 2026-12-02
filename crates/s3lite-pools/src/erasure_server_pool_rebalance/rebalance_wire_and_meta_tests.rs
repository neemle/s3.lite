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

#[test]
fn a_pool_rebalance_record_round_trips_every_field_it_carries() {
    let written = stats();
    let encoded = written.marshal_msg(Vec::new()).unwrap();

    let mut read = RebalanceStats::default();
    let rest = read.unmarshal_msg(&encoded).unwrap();

    assert!(rest.is_empty(), "the whole map is consumed");
    assert_eq!(read.init_free_space, 400);
    assert_eq!(read.init_capacity, 1000);
    assert_eq!(read.buckets, ["media", "logs"]);
    assert_eq!(read.rebalanced_buckets, ["logs"]);
    assert_eq!(read.bucket, "media");
    assert_eq!(read.object, "a/b.mp4");
    assert_eq!(read.num_objects, 7);
    assert_eq!(read.num_versions, 9);
    assert_eq!(read.bytes, 1234);
    assert!(read.participating);
    assert_eq!(read.info.start_time, stamp(1_700_000_000));
    assert_eq!(read.info.end_time, stamp(1_700_000_060));
    assert_eq!(read.info.status, REBAL_STOPPED);
}

#[test]
fn the_pool_rebalance_record_names_its_fields_in_the_order_the_encoder_writes_them() {
    let encoded = stats().marshal_msg(Vec::new()).unwrap();
    let (count, mut rest) = msgp::read_map_header_bytes(&encoded).unwrap();
    assert_eq!(count, 11);

    let mut names: Vec<String> = Vec::new();
    for _ in 0..count {
        let (key, after_key) = msgp::read_map_key_zc(rest).unwrap();
        names.push(String::from_utf8(key.to_vec()).unwrap());
        rest = msgp::skip(after_key).unwrap();
    }
    assert_eq!(names, ["ifs", "ic", "bus", "rbs", "bu", "ob", "no", "nv", "bs", "par", "inf"]);
    assert!(rest.is_empty());
}

#[test]
fn a_key_a_newer_node_added_is_skipped_and_the_rest_of_the_record_is_still_read() {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_bool(msgp::append_string(bytes, "futureField"), true);
    bytes = msgp::append_uint64(msgp::append_string(bytes, "no"), 7);

    let mut read = RebalanceStats::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.num_objects, 7);
    assert_eq!(read.num_versions, 0);
}

#[test]
fn a_rebalance_field_of_the_wrong_shape_names_the_field_that_failed() {
    let mut bytes = msgp::append_map_header(Vec::new(), 1);
    bytes = msgp::append_string(msgp::append_string(bytes, "ifs"), "not-a-number");

    let error = RebalanceStats::default().unmarshal_msg(&bytes).unwrap_err();
    assert!(format!("{error:#}").contains("InitFreeSpace"), "{error:#}");
}

#[test]
fn a_rebalance_record_cut_short_is_an_error_at_every_cut() {
    let encoded = meta().marshal_msg(Vec::new()).unwrap();
    for cut in [1, encoded.len() / 2, encoded.len() - 1] {
        let error = RebalanceMeta::default().unmarshal_msg(&encoded[..cut]).unwrap_err();
        assert!(error.to_string().starts_with("msgp"), "cut {cut}: {error:#}");
    }
}

#[test]
fn the_per_pool_statistics_keep_the_hole_of_a_pool_that_takes_no_part() {
    let written: Rstats = vec![Some(stats()), None, Some(RebalanceStats::default())];
    let encoded = rstats_marshal_msg(&written, Vec::new()).unwrap();

    let mut read = Rstats::default();
    assert!(rstats_unmarshal_msg(&mut read, &encoded).unwrap().is_empty());

    assert_eq!(read.len(), 3);
    assert_eq!(read[0].as_ref().unwrap().bucket, "media");
    assert!(read[1].is_none(), "a pool without statistics stays absent");
    assert_eq!(read[2].as_ref().unwrap().num_objects, 0);
}

#[test]
fn the_rebalance_metrics_record_carries_no_fields_and_leaves_the_reader_alone() {
    let encoded = RebalanceMetrics::default().marshal_msg(Vec::new()).unwrap();
    let (count, rest) = msgp::read_map_header_bytes(&encoded).unwrap();
    assert_eq!((count, rest.len()), (0, 0));

    let mut read = RebalanceMetrics::default();
    assert!(read.unmarshal_msg(&encoded).unwrap().is_empty());
}

#[test]
fn a_rebalanced_version_counts_one_object_only_when_it_is_the_latest_and_sizes_it_by_its_layout() {
    fn file(name: &str, latest: bool, deleted: bool, size: i64, data_blocks: usize, parity_blocks: usize) -> FileInfo {
        let mut info = FileInfo { name: name.to_string(), is_latest: latest, deleted, size, ..Default::default() };
        info.erasure.data_blocks = data_blocks;
        info.erasure.parity_blocks = parity_blocks;
        info
    }

    let mut counted = RebalanceStats::default();
    counted.update("media", &file("a.mp4", true, false, 100, 2, 1));
    assert_eq!((counted.num_objects, counted.num_versions, counted.bytes), (1, 1, 150), "100 * (2+1) / 2 on disk");
    assert_eq!(counted.bucket, "media");
    assert_eq!(counted.object, "a.mp4");

    counted.update("media", &file("b.mp4", false, false, 100, 2, 1));
    assert_eq!((counted.num_objects, counted.num_versions, counted.bytes), (1, 2, 300), "an older version is not an object");
    assert_eq!(counted.object, "b.mp4", "the last rebalanced object is kept for the resume");

    counted.update("media", &file("c.mp4", true, true, 100, 2, 1));
    assert_eq!((counted.num_objects, counted.num_versions, counted.bytes), (2, 3, 300), "a deleted version stores nothing");

    counted.update("media", &file("d.mp4", true, false, 100, 0, 0));
    assert_eq!((counted.num_objects, counted.num_versions, counted.bytes), (3, 4, 300), "metadata without a layout has no size");
}

#[test]
fn a_pool_joins_the_rebalance_only_when_its_free_space_is_below_the_goal() {
    let now = stamp(1_700_000_000);
    let joining = initial_pool_stats(&["media".to_string()], &PoolSpace { available_space: 100, total_space: 1000 }, 0.25, now);
    assert!(joining.participating);
    assert_eq!(joining.info.status, REBAL_STARTED);
    assert_eq!(joining.info.start_time, now);
    assert_eq!(joining.info.end_time, Timestamp::default());
    assert_eq!((joining.init_free_space, joining.init_capacity), (100, 1000));
    assert_eq!(joining.buckets, ["media"]);
    assert!(joining.rebalanced_buckets.is_empty());

    let staying = initial_pool_stats(&[], &PoolSpace { available_space: 900, total_space: 1000 }, 0.25, now);
    assert!(!staying.participating, "a pool with more free space than the goal is left alone");
    assert_eq!(staying.info.status, REBAL_NONE);
    assert_eq!(staying.info.start_time, Timestamp::default());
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

#[tokio::test]
async fn the_rebalance_record_is_saved_behind_its_header_and_read_back() {
    let store = Store::new(Read::Absent);
    let ctx = Ctx::background();

    meta().save_with_opts(&ctx, &store, ObjectOptions { max_parity: true, ..Default::default() }).await.unwrap();

    let puts = store.puts.lock().unwrap();
    assert_eq!(puts.len(), 1);
    let put = &puts[0];
    assert_eq!((put.bucket.as_str(), put.object.as_str()), (store.dirs.meta(), REBAL_META_NAME));
    assert!(put.max_parity, "the caller asked for the parity copy of the record");
    assert_eq!(&put.body[0..2], &REBAL_META_FMT.to_le_bytes());
    assert_eq!(&put.body[2..4], &REBAL_META_VER.to_le_bytes());
    drop(puts);

    let saved = Store::new(Read::Body(store.body().unwrap()));
    let mut read = RebalanceMeta::default();
    read.load(&ctx, &saved).await.unwrap();

    assert_eq!(read.stopped_at, stamp(1_700_000_060));
    assert_eq!(read.id, "rebalance-1");
    assert_eq!(read.percent_free_goal, 0.25);
    assert_eq!(read.pool_stats.len(), 2);
    assert_eq!(read.pool_stats[0].as_ref().unwrap().object, "a/b.mp4");
    assert!(read.pool_stats[1].is_none());
}

#[tokio::test]
async fn a_rebalance_record_written_by_the_default_call_keeps_the_plain_write_options() {
    let store = Store::new(Read::Absent);
    RebalanceMeta::default().save(&Ctx::background(), &store).await.unwrap();
    let puts = store.puts.lock().unwrap();
    assert!(!puts[0].max_parity, "save() does not ask for the parity copy");
    assert_eq!(puts[0].body.len(), 4 + RebalanceMeta::default().marshal_msg(Vec::new()).unwrap().len());
}

#[tokio::test]
async fn a_rebalance_record_file_that_is_absent_or_broken_from_a_drive_is_told_apart() {
    let ctx = Ctx::background();

    let absent = RebalanceMeta::default().load(&ctx, &Store::new(Read::Absent)).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, s3lite_etcd::cmd::ConfigError>(&absent).is_some(), "an absent file is a missing configuration: {absent:#}");

    let broken_drive = RebalanceMeta::default().load(&ctx, &Store::new(Read::Fails)).await.unwrap_err();
    assert_eq!(broken_drive.to_string(), "the drives do not answer");
}

#[tokio::test]
async fn a_rebalance_record_file_with_a_foreign_header_or_no_body_is_refused_before_it_is_parsed() {
    let ctx = Ctx::background();

    let empty = RebalanceMeta::default().load(&ctx, &Store::new(Read::Body(Vec::new()))).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, s3lite_etcd::cmd::ConfigError>(&empty).is_some(), "a file with no bytes at all is read as a missing configuration: {empty:#}");

    for (name, body) in [("four header bytes", vec![REBAL_META_FMT as u8, 0, REBAL_META_VER as u8, 0]), ("three bytes", vec![0, 0, 0])] {
        let error = RebalanceMeta::default().load(&ctx, &Store::new(Read::Body(body))).await.unwrap_err();
        assert_eq!(error.to_string(), "rebalanceMeta: no data", "{name}: {error:#}");
    }

    let mut foreign_format = vec![7u8, 0, REBAL_META_VER as u8, 0];
    foreign_format.extend_from_slice(&RebalanceMeta::default().marshal_msg(Vec::new()).unwrap());
    let error = RebalanceMeta::default().load(&ctx, &Store::new(Read::Body(foreign_format))).await.unwrap_err();
    assert_eq!(error.to_string(), "rebalanceMeta: unknown format: 7");

    let mut foreign_version = vec![REBAL_META_FMT as u8, 0, 9u8, 0];
    foreign_version.extend_from_slice(&RebalanceMeta::default().marshal_msg(Vec::new()).unwrap());
    let error = RebalanceMeta::default().load(&ctx, &Store::new(Read::Body(foreign_version))).await.unwrap_err();
    assert_eq!(error.to_string(), "rebalanceMeta: unknown version: 9");
}

#[tokio::test]
async fn a_rebalance_record_file_whose_body_is_not_a_record_is_refused() {
    let mut body = vec![REBAL_META_FMT as u8, 0, REBAL_META_VER as u8, 0];
    body.extend_from_slice(b"this is not a msgp map");

    let error = RebalanceMeta::default().load(&Ctx::background(), &Store::new(Read::Body(body))).await.unwrap_err();
    assert!(error.to_string().starts_with("msgp") && error.to_string().contains("map"), "the guard replaces only a panic, so a body that is not a map reaches the caller as the decoder error: {error:#}");
}