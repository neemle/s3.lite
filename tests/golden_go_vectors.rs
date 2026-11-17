//! Byte vectors captured from the real Go implementation (DOS-83 oracle). The vectors in
//! tests/fixtures/go_oracle/go_vectors.json are produced by scripts/gen_go_oracle.sh, which runs a scratch Go test
//! (scripts/go_oracle/go/zz_oracle_vectors_test.go, compiled into package cmd of go-src via `go test -overlay`) that
//! msgp-encodes fixed populated values. Every vector is checked twice:
//!   * decode(Go bytes) -> encode must give the same bytes (the decoder accepts what Go writes and the encoder is canonical);
//!   * the same value built in Rust must encode to exactly the Go bytes (the encoder is what Go would write).
//! Maps in the vectors have at most one entry because Go map iteration (and therefore msgp output) is unordered.
use s3lite_time::Timestamp;
use chrono::{DateTime, TimeZone, Utc};
use indexmap::IndexMap;
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_msgp as msgp;
use std::collections::HashMap;
use std::sync::atomic::Ordering;

const VECTORS: &str = include_str!("fixtures/go_oracle/go_vectors.json");

fn vectors() -> serde_json::Map<String, serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(VECTORS).unwrap().as_object().unwrap().clone()
}

fn vec_bytes(name: &str) -> Vec<u8> {
    hex::decode(vectors().get(name).unwrap_or_else(|| panic!("vector {} missing", name)).as_str().unwrap()).unwrap()
}

fn uid(s: &str) -> [u8; 16] {
    let h: String = s.chars().filter(|c| *c != '-').collect();
    hex::decode(h).unwrap().try_into().unwrap()
}

fn mt() -> Timestamp {
    Utc.timestamp_opt(1_700_000_000, 123_456_789).unwrap().into()
}

fn mt_nanos() -> i64 {
    1_700_000_000i64 * 1_000_000_000 + 123_456_789
}

fn first_diff(a: &[u8], b: &[u8]) -> String {
    let n = a.iter().zip(b.iter()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
    format!("len {} vs {}, first difference at {}: rust {} | go {}", a.len(), b.len(), n, hex::encode(&a[n.saturating_sub(8)..(n + 24).min(a.len())]), hex::encode(&b[n.saturating_sub(8)..(n + 24).min(b.len())]))
}

macro_rules! msgp_vector {
    ($name:expr_2021, $t:ty, $value:expr_2021) => {{
        let go = vec_bytes($name);
        // 1. decode what Go wrote, re-encode
        let mut dec = <$t>::default();
        let rest = dec.UnmarshalMsg(&go).unwrap_or_else(|e| panic!("{}: decode of Go bytes failed: {:#}", $name, e));
        assert!(rest.is_empty(), "{}: {} trailing bytes after decode", $name, rest.len());
        let again = dec.MarshalMsg(Vec::new()).unwrap();
        assert_eq!(again, go, "{}: decode->encode differs ({})", $name, first_diff(&again, &go));
        // 2. encode the same value built in Rust
        let v: $t = $value;
        let mine = v.MarshalMsg(Vec::new()).unwrap();
        assert_eq!(mine, go, "{}: Rust-built value differs from Go ({})", $name, first_diff(&mine, &go));
        eprintln!("  proven vs Go bytes: {:<34} {} bytes", $name, go.len());
    }};
}

fn sys1(k: &str, v: &[u8]) -> msgp::Nilable<IndexMap<String, Vec<u8>>> {
    msgp::Nilable::new(IndexMap::from([(k.to_string(), v.to_vec())]))
}

fn obj_full() -> xlMetaV2Object {
    xlMetaV2Object {
        VersionID: uid("11111111-2222-3333-4444-555555555555"),
        DataDir: uid("fedcba98-7654-3210-fedc-ba9876543210"),
        ErasureAlgorithm: ReedSolomon,
        ErasureM: 2,
        ErasureN: 2,
        ErasureBlockSize: 1048576,
        ErasureIndex: 3,
        ErasureDist: vec![3, 4, 1, 2],
        BitrotChecksumAlgo: HighwayHash,
        PartNumbers: vec![1, 2, 3],
        PartETags: msgp::Nilable::new(vec!["e1".into(), "e2".into(), "e3".into()]),
        PartSizes: vec![5242880, 5242880, 1000],
        PartActualSizes: msgp::Nilable::new(vec![5242880, 5242880, 1000]),
        PartIndices: msgp::Nilable::new(vec![vec![1, 2], vec![], vec![3]]),
        Size: 10486760,
        ModTime: mt_nanos(),
        MetaSys: sys1("X-Minio-Internal-actual-size", b"10486760"),
        MetaUser: msgp::Nilable::new(IndexMap::from([("content-type".to_string(), "application/octet-stream".to_string())])),
    }
}

fn erasure_info() -> ErasureInfo {
    ErasureInfo {
        Algorithm: "reedsolomon".into(),
        DataBlocks: 2,
        ParityBlocks: 2,
        BlockSize: 10485760,
        Index: 1,
        Distribution: vec![1, 2, 3, 4],
        Checksums: vec![
            ChecksumInfo { PartNumber: 1, Algorithm: HighwayHash256S, Hash: vec![9, 8, 7] },
            ChecksumInfo { PartNumber: 2, Algorithm: HighwayHash256, Hash: vec![] },
        ],
    }
}

fn stat_info() -> StatInfo {
    StatInfo { Size: 1234, ModTime: mt(), Name: "obj".into(), Dir: false, Mode: 0o644 }
}

#[test]
fn go_vectors_xl_meta_types() {
    let vid1 = uid("11111111-2222-3333-4444-555555555555");
    let vid2 = uid("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee");

    msgp_vector!(
        "xlMetaV2VersionHeader",
        xlMetaV2VersionHeader,
        xlMetaV2VersionHeader { VersionID: vid1, ModTime: mt_nanos(), Signature: [1, 2, 3, 4], Type: ObjectType, Flags: xlFlagUsesDataDir | xlFlagInlineData, EcN: 2, EcM: 2 }
    );
    msgp_vector!(
        "xlMetaV2VersionHeader_delete",
        xlMetaV2VersionHeader,
        xlMetaV2VersionHeader { VersionID: vid2, ModTime: -5, Signature: [0xff, 0, 0xaa, 0x55], Type: DeleteType, Flags: xlFlagFreeVersion, EcN: 0, EcM: 0 }
    );
    msgp_vector!(
        "xlMetaV2DeleteMarker",
        xlMetaV2DeleteMarker,
        xlMetaV2DeleteMarker { VersionID: vid2, ModTime: mt_nanos(), MetaSys: sys1("X-Minio-Internal-replication-status", b"COMPLETED") }
    );
    msgp_vector!("xlMetaV2DeleteMarker_nilmeta", xlMetaV2DeleteMarker, xlMetaV2DeleteMarker { VersionID: vid2, ModTime: 42, MetaSys: msgp::Nilable::nil() });
    msgp_vector!("xlMetaV2DeleteMarker_emptymeta", xlMetaV2DeleteMarker, xlMetaV2DeleteMarker { VersionID: vid2, ModTime: 42, MetaSys: msgp::Nilable::make() });

    msgp_vector!("xlMetaV2Object", xlMetaV2Object, obj_full());
    let mut o = obj_full();
    o.PartETags = msgp::Nilable::nil();
    o.PartActualSizes = msgp::Nilable::nil();
    o.PartIndices = msgp::Nilable::nil();
    o.MetaSys = msgp::Nilable::nil();
    o.MetaUser = msgp::Nilable::nil();
    msgp_vector!("xlMetaV2Object_nils", xlMetaV2Object, o.clone());
    o.PartETags = msgp::Nilable::make();
    o.PartActualSizes = msgp::Nilable::make();
    o.PartIndices = msgp::Nilable::make();
    o.MetaSys = msgp::Nilable::make();
    o.MetaUser = msgp::Nilable::make();
    msgp_vector!("xlMetaV2Object_empties", xlMetaV2Object, o);

    msgp_vector!(
        "xlMetaV2Version_object",
        xlMetaV2Version,
        xlMetaV2Version { Type: ObjectType, ObjectV2: Some(Box::new(obj_full())), WrittenByVersion: 1700000000, ..Default::default() }
    );
    msgp_vector!(
        "xlMetaV2Version_delete",
        xlMetaV2Version,
        xlMetaV2Version {
            Type: DeleteType,
            DeleteMarker: Some(Box::new(xlMetaV2DeleteMarker { VersionID: vid2, ModTime: 7, MetaSys: msgp::Nilable::nil() })),
            WrittenByVersion: 1700000000,
            ..Default::default()
        }
    );
}

#[test]
fn go_vectors_legacy_v1_types() {
    msgp_vector!("ErasureInfo", ErasureInfo, erasure_info());
    msgp_vector!("ErasureInfo_empty", ErasureInfo, ErasureInfo::default());
    msgp_vector!("ChecksumInfo", ChecksumInfo, ChecksumInfo { PartNumber: 1, Algorithm: HighwayHash256S, Hash: vec![9, 8, 7] });
    msgp_vector!("StatInfo", StatInfo, stat_info());
    msgp_vector!(
        "ObjectPartInfo",
        ObjectPartInfo,
        ObjectPartInfo {
            ETag: "etag-1".into(),
            Number: 2,
            Size: 100,
            ActualSize: 90,
            ModTime: mt(),
            Index: vec![0xde, 0xad],
            Checksums: Some(HashMap::from([("CRC32C".to_string(), "AAAAAA==".to_string())])),
            Error: "oops".into(),
        }
    );
    msgp_vector!("ObjectPartInfo_min", ObjectPartInfo, ObjectPartInfo { Number: 1, Size: 5, ..Default::default() });
    msgp_vector!(
        "xlMetaV1Object",
        xlMetaV1Object,
        xlMetaV1Object {
            Version: "1.0.2".into(),
            Format: "xl".into(),
            Stat: stat_info(),
            Erasure: erasure_info(),
            Srv: xlMetaV1ObjectSrv { Release: "RELEASE.2020-01-01T00-00-00Z".into() },
            Meta: Some(HashMap::from([("etag".to_string(), "abc".to_string())])),
            Parts: vec![ObjectPartInfo { ETag: "e".into(), Number: 1, Size: 5, ActualSize: 5, ModTime: mt(), ..Default::default() }],
            VersionID: String::new(),
            DataDir: "legacy".into(),
        }
    );
}

fn file_info() -> FileInfo {
    FileInfo {
        Volume: "bucket".into(),
        Name: "dir/obj".into(),
        VersionID: "11111111-2222-3333-4444-555555555555".into(),
        IsLatest: true,
        Deleted: false,
        TransitionStatus: "complete".into(),
        TransitionedObjName: "tobj".into(),
        TransitionTier: "TIER".into(),
        TransitionVersionID: "tv1".into(),
        ExpireRestored: true,
        DataDir: "fedcba98-7654-3210-fedc-ba9876543210".into(),
        XLV1: false,
        ModTime: mt(),
        Size: 12345,
        Mode: 0o644,
        WrittenByVersion: 1700000000,
        Metadata: HashMap::from([("etag".to_string(), "d41d8cd98f00b204e9800998ecf8427e".to_string())]),
        Parts: vec![ObjectPartInfo { ETag: "e1".into(), Number: 1, Size: 100, ActualSize: 100, ModTime: mt(), ..Default::default() }],
        Erasure: erasure_info(),
        MarkDeleted: true,
        ReplicationState: ReplicationState {
            ReplicaTimeStamp: mt(),
            ReplicaStatus: s3lite_api::domain::bucket_rules::replication::StatusType("REPLICA".into()),
            DeleteMarker: true,
            ReplicationTimeStamp: mt(),
            ReplicationStatusInternal: "arn1=COMPLETED;".into(),
            VersionPurgeStatusInternal: "arn1=PENDING;".into(),
            ReplicateDecisionStr: "arn1=true;false;arn1;".into(),
            Targets: HashMap::from([("arn1".to_string(), s3lite_api::domain::bucket_rules::replication::StatusType("COMPLETED".into()))]),
            PurgeTargets: HashMap::from([("arn1".to_string(), s3lite_api::domain::bucket_rules::replication::VersionPurgeStatusType("PENDING".into()))]),
            ResetStatusesMap: HashMap::from([("arn1".to_string(), "reset-id".to_string())]),
        },
        Data: Some(b"inline-data".to_vec()),
        NumVersions: 3,
        SuccessorModTime: mt(),
        Fresh: true,
        Idx: 5,
        Checksum: Some(vec![1, 2, 3]),
        Versioned: true,
    }
}

#[test]
fn go_vectors_file_info_bucket_metadata_pool_meta() {
    msgp_vector!("FileInfo", FileInfo, file_info());
    // The zero FileInfo: Go time.Time{} is year 1 and so is the default Time; decode must give back Go's bytes.
    let go = vec_bytes("FileInfo_empty");
    let mut dec = FileInfo::default();
    assert!(dec.UnmarshalMsg(&go).unwrap().is_empty());
    let again = dec.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(again, go, "FileInfo_empty: {}", first_diff(&again, &go));

    let t = |s: i64| mt() + chrono::Duration::seconds(s);
    msgp_vector!(
        "BucketMetadata",
        BucketMetadata,
        BucketMetadata {
            Name: "bucket".into(),
            Created: mt(),
            LockEnabled: true,
            PolicyConfigJSON: br#"{"Version":"2012-10-17"}"#.to_vec(),
            NotificationConfigXML: b"<n/>".to_vec(),
            LifecycleConfigXML: b"<l/>".to_vec(),
            ObjectLockConfigXML: b"<o/>".to_vec(),
            VersioningConfigXML: b"<v/>".to_vec(),
            EncryptionConfigXML: b"<e/>".to_vec(),
            TaggingConfigXML: b"<t/>".to_vec(),
            QuotaConfigJSON: br#"{"quota":1}"#.to_vec(),
            ReplicationConfigXML: b"<r/>".to_vec(),
            BucketTargetsConfigJSON: b"[]".to_vec(),
            BucketTargetsConfigMetaJSON: b"{}".to_vec(),
            CorsConfigXML: b"<c/>".to_vec(),
            PolicyConfigUpdatedAt: mt(),
            ObjectLockConfigUpdatedAt: t(1),
            EncryptionConfigUpdatedAt: t(2),
            TaggingConfigUpdatedAt: t(3),
            QuotaConfigUpdatedAt: t(4),
            ReplicationConfigUpdatedAt: t(5),
            VersioningConfigUpdatedAt: t(6),
            LifecycleConfigUpdatedAt: t(7),
            NotificationConfigUpdatedAt: t(8),
            BucketTargetsConfigUpdatedAt: t(9),
            BucketTargetsConfigMetaUpdatedAt: t(10),
            CorsConfigUpdatedAt: t(11),
            ..Default::default()
        }
    );
    let go = vec_bytes("BucketMetadata_min");
    let mut dec = BucketMetadata::default();
    assert!(dec.UnmarshalMsg(&go).unwrap().is_empty());
    assert_eq!(dec.Name, "b2");
    let again = dec.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(again, go, "BucketMetadata_min: {}", first_diff(&again, &go));

    msgp_vector!(
        "poolMeta",
        poolMeta,
        poolMeta {
            Version: 1,
            Pools: vec![
                PoolStatus {
                    ID: 0,
                    CmdLine: "/data/d{1...4}".into(),
                    LastUpdate: mt(),
                    Decommission: Some(PoolDecommissionInfo {
                        StartTime: mt(),
                        StartSize: 100,
                        TotalSize: 1000,
                        CurrentSize: 900,
                        Complete: false,
                        Failed: true,
                        Canceled: false,
                        QueuedBuckets: vec!["a".into(), "b".into()],
                        DecommissionedBuckets: vec!["c".into()],
                        Bucket: "a".into(),
                        Prefix: "p/".into(),
                        Object: "o".into(),
                        ItemsDecommissioned: 5,
                        ItemsDecommissionFailed: 1,
                        BytesDone: 50,
                        BytesFailed: 2,
                    }),
                },
                PoolStatus { ID: 1, CmdLine: "/data2".into(), LastUpdate: mt(), Decommission: None },
            ],
            dontSave: false,
        }
    );
}

/// Whole xl.meta files (header + versions + inline data + CRC) built through AddVersion/AppendTo.
#[test]
fn go_vectors_xl_meta_containers() {
    // The xl.meta stems live in s3lite-types and read the version stamp through the server-environment hook.
    s3lite_services::envs::types_env::install_server_env(s3lite_services::cmd::app());
    app().rt.version_unix.store(1_700_000_000, Ordering::SeqCst);
    let vid1 = "11111111-2222-3333-4444-555555555555";
    let vid2 = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let vid3 = "01234567-89ab-cdef-0123-456789abcdef";
    let dd1 = "fedcba98-7654-3210-fedc-ba9876543210";
    let dd2 = "0f0e0d0c-0b0a-0908-0706-050403020100";
    let mkfi = |vid: &str, dd: &str, size: i64, modt: Timestamp, data: Option<&[u8]>, parts: Vec<ObjectPartInfo>, meta: (&str, &str)| FileInfo {
        Volume: "bucket".into(),
        Name: "obj".into(),
        VersionID: if vid == "null" { String::new() } else { vid.into() },
        DataDir: dd.into(),
        ModTime: modt,
        Size: size,
        Metadata: HashMap::from([(meta.0.to_string(), meta.1.to_string())]),
        Parts: parts,
        Data: data.map(|d| d.to_vec()),
        Erasure: ErasureInfo { Algorithm: "ReedSolomon".into(), DataBlocks: 2, ParityBlocks: 2, BlockSize: 1048576, Index: 1, Distribution: vec![1, 2, 3, 4], Checksums: vec![] },
        ..Default::default()
    };
    let p1 = || vec![ObjectPartInfo { ETag: String::new(), Number: 1, Size: 11, ActualSize: 11, ..Default::default() }];
    let p3 = || {
        vec![
            ObjectPartInfo { ETag: "a".into(), Number: 1, Size: 5242880, ActualSize: 5242880, ..Default::default() },
            ObjectPartInfo { ETag: "b".into(), Number: 2, Size: 5242880, ActualSize: 5242880, ..Default::default() },
            ObjectPartInfo { ETag: "c".into(), Number: 3, Size: 10, ActualSize: 10, ..Default::default() },
        ]
    };
    let hello = Some(&b"hello world"[..]);
    let etag1 = ("etag", "5eb63bbbe01eeed093cb22bb8f5acdc3");
    let del = || FileInfo { Volume: "bucket".into(), Name: "obj".into(), VersionID: vid2.into(), Deleted: true, ModTime: mt() + chrono::Duration::seconds(2), ..Default::default() };

    let check = |name: &str, fis: Vec<FileInfo>| {
        let go = vec_bytes(name);
        let mut x = xlMetaV2::default();
        for f in fis {
            x.AddVersion(f).unwrap_or_else(|e| panic!("{}: AddVersion: {:#}", name, e));
        }
        let mine = x.AppendTo(Vec::new()).unwrap();
        assert_eq!(mine, go, "{}: Rust container differs from Go ({})", name, first_diff(&mine, &go));
        // and Rust must load Go's file and write it back unchanged
        let mut y = xlMetaV2::default();
        y.Load(&go).unwrap_or_else(|e| panic!("{}: Load of Go file: {:#}", name, e));
        let back = y.AppendTo(Vec::new()).unwrap();
        assert_eq!(back, go, "{}: load->append differs ({})", name, first_diff(&back, &go));
        eprintln!("  proven vs Go bytes: {:<34} {} bytes (full xl.meta)", name, go.len());
    };
    check("xlmeta_inline_single", vec![mkfi(vid1, dd1, 11, mt(), hello, p1(), etag1)]);
    check("xlmeta_inline_nullver", vec![mkfi("null", dd1, 11, mt(), hello, p1(), ("content-type", "text/plain"))]);
    check(
        "xlmeta_versions_with_delete",
        vec![
            mkfi(vid1, dd1, 11, mt(), hello, p1(), etag1),
            del(),
            mkfi(vid3, dd2, 10485770, mt() + chrono::Duration::seconds(1), None, p3(), ("etag", "deadbeef-3")),
        ],
    );
    check("xlmeta_delete_only", vec![del()]);

    // legacy version in a v2 container
    {
        let go = vec_bytes("xlmeta_legacy_single");
        let v1 = xlMetaV1Object {
            Version: "1.0.1".into(),
            Format: "xl".into(),
            Stat: StatInfo { Size: 5, ModTime: mt(), Name: "obj".into(), Dir: false, Mode: 0 },
            Erasure: ErasureInfo {
                Algorithm: "reedsolomon".into(),
                DataBlocks: 2,
                ParityBlocks: 2,
                BlockSize: 10485760,
                Index: 1,
                Distribution: vec![1, 2, 3, 4],
                Checksums: vec![ChecksumInfo { PartNumber: 1, Algorithm: HighwayHash256S, Hash: vec![1, 2, 3] }],
            },
            Meta: Some(HashMap::from([("etag".to_string(), "abc".to_string())])),
            Parts: vec![ObjectPartInfo { ETag: String::new(), Number: 1, Size: 5, ActualSize: 5, ModTime: mt(), ..Default::default() }],
            DataDir: "legacy".into(),
            ..Default::default()
        };
        let mut x = xlMetaV2::default();
        x.AddLegacy(v1).unwrap();
        let mine = x.AppendTo(Vec::new()).unwrap();
        assert_eq!(mine, go, "xlmeta_legacy_single: {}", first_diff(&mine, &go));
        let mut y = xlMetaV2::default();
        y.Load(&go).unwrap();
        assert_eq!(y.AppendTo(Vec::new()).unwrap(), go, "xlmeta_legacy_single load->append");
        eprintln!("  proven vs Go bytes: {:<34} {} bytes (full xl.meta)", "xlmeta_legacy_single", go.len());
    }

    // DeleteVersion of an object under a delete marker
    {
        let go = vec_bytes("xlmeta_after_delete_version");
        let mut x = xlMetaV2::default();
        x.AddVersion(mkfi(vid1, dd1, 11, mt(), hello, p1(), etag1)).unwrap();
        x.AddVersion(del()).unwrap();
        x.DeleteVersion(FileInfo { Volume: "bucket".into(), Name: "obj".into(), VersionID: vid1.into(), ..Default::default() }).unwrap();
        let mine = x.AppendTo(Vec::new()).unwrap();
        assert_eq!(mine, go, "xlmeta_after_delete_version: {}", first_diff(&mine, &go));
        eprintln!("  proven vs Go bytes: {:<34} {} bytes (full xl.meta)", "xlmeta_after_delete_version", go.len());
    }
}

/// format.json as written by Go (encoding/json of formatErasureV3).
#[test]
fn go_vectors_format_json() {
    let go = vec_bytes("format_erasure_json");
    let f: formatErasureV3 = serde_json::from_slice(&go).unwrap();
    assert_eq!(f.Erasure.Sets[0].len(), 4);
    let back = serde_json::to_vec(&f).unwrap();
    assert_eq!(String::from_utf8_lossy(&back), String::from_utf8_lossy(&go), "format.json must re-serialise identically");
}
