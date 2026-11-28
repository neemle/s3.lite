use super::*;
use crate::internal::hash;
use s3lite_ports::cmd::engine_vocab::{ObjectMetaEncryptFn, ReplicaContentGuardFn};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::io::Cursor;

#[test]
fn copy_policy_distinguishes_updates_references_and_content_rewrites() {
    const FIRST: &str = "00000000-0000-0000-0000-000000000011";
    const NEXT: &str = "00000000-0000-0000-0000-000000000012";
    let cases = [
        ("same explicit version", FIRST, FIRST, true, false, Some(false)),
        ("unversioned source and destination", "", "", false, false, Some(false)),
        ("new version of modern content", FIRST, NEXT, true, false, Some(true)),
        ("first version of modern content", "", NEXT, true, false, Some(true)),
        ("legacy content", FIRST, NEXT, true, true, None),
        ("unassigned ids in a versioned bucket", "", "", true, false, None),
        ("versioned source without destination versioning", FIRST, "", false, false, None),
    ];

    for (label, source_id, destination_id, versioned, legacy, expected) in cases {
        let source_info = ObjectInfo { legacy, ..Default::default() };
        let source_options = ObjectOptions {
            version_id: source_id.into(),
            ..Default::default()
        };
        let destination_options = ObjectOptions {
            version_id: destination_id.into(),
            versioned,
            ..Default::default()
        };
        assert_eq!(in_place_copy(&source_info, &source_options, &destination_options), expected, "{label}");
    }
}

#[test]
fn legacy_copy_policy_keeps_existing_versions_and_rewrites_new_versions() {
    const SOURCE_VERSION: &str = "00000000-0000-0000-0000-000000000011";
    const NEW_VERSION: &str = "00000000-0000-0000-0000-000000000012";
    let source = ObjectInfo { legacy: true, ..Default::default() };
    let cases = [
        ("addressed version", SOURCE_VERSION, SOURCE_VERSION, true, Some(false)),
        ("unversioned object", "", "", false, Some(false)),
        ("new version", SOURCE_VERSION, NEW_VERSION, true, None),
    ];

    for (label, source_id, destination_id, versioned, expected) in cases {
        let source_options = ObjectOptions { version_id: source_id.into(), ..Default::default() };
        let destination_options = ObjectOptions {
            version_id: destination_id.into(),
            versioned,
            ..Default::default()
        };
        assert_eq!(in_place_copy(&source, &source_options, &destination_options), expected, "{label}");
    }
}

#[test]
fn copy_put_options_use_selected_source_metadata_and_destination_write_settings() {
    let source_info = ObjectInfo {
        user_defined: HashMap::from([("x-amz-meta-album".into(), "summer".into())]),
        ..Default::default()
    };
    let encrypt: ObjectMetaEncryptFn = Arc::new(|_, bytes| bytes.to_vec());
    let guard: ReplicaContentGuardFn = Arc::new(|_, _, _, _, _| Box::pin(async { Ok(()) }));
    let resolver: GetObjectInfoFn =
        Arc::new(|_, _, _, _| Box::pin(async { Ok(ObjectInfo::default()) }));
    let destination = ObjectOptions {
        user_defined: HashMap::from([("x-amz-meta-album".into(), "spring".into())]),
        version_id: "00000000-0000-0000-0000-000000000012".into(),
        versioned: true,
        version_suspended: true,
        m_time: Timestamp::from_secs_nanos(1_700_000_000, 23),
        no_lock: true,
        preserve_e_tag: "0123456789abcdef0123456789abcdef".into(),
        encrypt_fn: Some(encrypt.clone()),
        want_checksum: Some(hash::Checksum {
            type_: hash::CHECKSUM_CRC32,
            encoded: "AAAAAA==".into(),
            raw: vec![0; 4],
            ..Default::default()
        }),
        want_server_side_checksum_type: hash::CHECKSUM_CRC32_C,
        replication_request: true,
        replica_lock_reconcile: true,
        data_movement: true,
        replica_object_info: Some(resolver.clone()),
        replica_content_guard: Some(guard.clone()),
        part_number: 4,
        delete_prefix: true,
        want_checksum_type: "FULL_OBJECT".into(),
        ..Default::default()
    };

    let mut put = copy_put_options(&source_info, &destination);
    assert_eq!(put.user_defined, source_info.user_defined);
    put.user_defined.insert("x-amz-meta-album".into(), "autumn".into());
    assert_eq!(source_info.user_defined["x-amz-meta-album"], "summer");
    assert_eq!(destination.user_defined["x-amz-meta-album"], "spring");
    assert_eq!(put.version_id, destination.version_id);
    assert_eq!(put.m_time, destination.m_time);
    assert_eq!(put.preserve_e_tag, destination.preserve_e_tag);
    assert!(put.versioned && put.version_suspended && put.no_lock);
    assert!(put.replication_request && put.replica_lock_reconcile && put.data_movement);
    assert_eq!(put.want_checksum, destination.want_checksum);
    assert_eq!(put.want_server_side_checksum_type, hash::CHECKSUM_CRC32_C);
    assert!(Arc::ptr_eq(put.encrypt_fn.as_ref().unwrap(), &encrypt));
    assert!(Arc::ptr_eq(put.replica_object_info.as_ref().unwrap(), &resolver));
    assert!(Arc::ptr_eq(put.replica_content_guard.as_ref().unwrap(), &guard));
    assert_eq!(put.part_number, 0);
    assert!(!put.delete_prefix);
    assert!(put.want_checksum_type.is_empty());
}

fn memory_reader(bytes: &'static [u8]) -> Arc<hash::Reader> {
    Arc::new(hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(bytes)))),
        hash::Options {
            size: bytes.len() as i64,
            actual_size: bytes.len() as i64,
            ..Default::default()
        },
    ).unwrap())
}

#[test]
fn exclusive_copy_reader_reuses_unique_owner_and_detaches_shared_container() {
    let body = memory_reader(b"body");
    let raw = memory_reader(b"raw");
    let checksum = memory_reader(b"checksum");
    let mut put = Arc::new(PutObjReader {
        reader: Some(body.clone()),
        raw_reader: Some(raw.clone()),
        checksum_reader: Some(checksum.clone()),
        seal_md5_fn: Some(Box::new(|bytes| bytes.to_vec())),
    });

    let original = Arc::as_ptr(&put);
    let unique = exclusive_reader(&mut put);
    assert_eq!(std::ptr::from_ref(unique), original);
    assert_eq!(unique.seal_md5_fn.as_ref().unwrap()(b"digest"), b"digest");

    let shared = put.clone();
    let detached = exclusive_reader(&mut put);
    assert_ne!(std::ptr::from_ref(detached), original);
    assert!(Arc::ptr_eq(detached.reader.as_ref().unwrap(), &body));
    assert!(Arc::ptr_eq(detached.raw_reader.as_ref().unwrap(), &raw));
    assert!(Arc::ptr_eq(detached.checksum_reader.as_ref().unwrap(), &checksum));
    assert!(detached.seal_md5_fn.is_none());
    assert!(detached.checksum_reader.take().is_some());
    assert!(shared.checksum_reader.is_some());
    assert_eq!(shared.seal_md5_fn.as_ref().unwrap()(b"digest"), b"digest");
}

#[tokio::test]
async fn content_copy_without_body_returns_typed_argument_error_before_storage() {
    let deps = ObjectLayerDeps::standalone();
    let set = Arc::new(ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(|| panic!("copy without a body must fail before reaching drives")),
        get_lockers: Arc::new(|| panic!("copy without a body must fail before acquiring locks")),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: deps.clone(),
    });
    let sets = ErasureSets {
        sets: vec![set],
        format: Default::default(),
        erasure_disks_mu: Default::default(),
        erasure_disks: Default::default(),
        erasure_lockers: Vec::new(),
        erasure_lock_owner: String::new(),
        endpoints: Default::default(),
        endpoint_strings: Vec::new(),
        set_count: 1,
        set_drive_count: 4,
        default_parity_count: 2,
        pool_index: 0,
        distribution_algo: FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1.into(),
        deployment_id: [0; 16],
        last_connect_disks_op_time: Default::default(),
        deps,
    };

    let result = sets.copy_object(CopySpec {
        src_bucket: "photos",
        src_object: "cover.jpg",
        dst_bucket: "archive",
        dst_object: "cover.jpg",
        src_info: ObjectInfo::default(),
        src_opts: ObjectOptions::default(),
        dst_opts: ObjectOptions::default(),
    }).await;
    let Err(error) = result else {
        panic!("content copy without a body unexpectedly succeeded");
    };
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
}
