//! Storage REST route constants.
//! The literals are the values of the Go build (go-src cmd/storage-rest-common.go), copied at port time; a change is a wire break.
use s3lite_rpc_proto::cmd::{
    STORAGE_REST_BITROT_ALGO, STORAGE_REST_BITROT_HASH, STORAGE_REST_COUNT, STORAGE_REST_DIR_PATH,
    STORAGE_REST_DISK_ID, STORAGE_REST_DRIVE_QUORUM, STORAGE_REST_DST_PATH,
    STORAGE_REST_DST_VOLUME, STORAGE_REST_FILE_PATH, STORAGE_REST_FORCE_DELETE, STORAGE_REST_GLOB,
    STORAGE_REST_HEALING, STORAGE_REST_INCL_FREE_VERSIONS, STORAGE_REST_LENGTH,
    STORAGE_REST_METHOD_APPEND_FILE, STORAGE_REST_METHOD_CLEAN_ABANDONED,
    STORAGE_REST_METHOD_CREATE_FILE, STORAGE_REST_METHOD_DELETE_BULK,
    STORAGE_REST_METHOD_DELETE_VERSIONS, STORAGE_REST_METHOD_HEALTH, STORAGE_REST_METHOD_LIST_DIR,
    STORAGE_REST_METHOD_READ_ALL, STORAGE_REST_METHOD_READ_FILE,
    STORAGE_REST_METHOD_READ_FILE_STREAM, STORAGE_REST_METHOD_READ_PARTS,
    STORAGE_REST_METHOD_READ_VERSION, STORAGE_REST_METHOD_READ_XL, STORAGE_REST_METHOD_RENAME_FILE,
    STORAGE_REST_METHOD_STAT_INFO_FILE, STORAGE_REST_METHOD_VERIFY_FILE,
    STORAGE_REST_METHOD_WRITE_ALL, STORAGE_REST_METRICS, STORAGE_REST_OFFSET,
    STORAGE_REST_ORIG_VOLUME, STORAGE_REST_PREFIX, STORAGE_REST_RANGE, STORAGE_REST_SRC_PATH,
    STORAGE_REST_SRC_VOLUME, STORAGE_REST_TOTAL_VERSIONS, STORAGE_REST_VERSION,
    STORAGE_REST_VERSION_ID, STORAGE_REST_VERSION_PREFIX, STORAGE_REST_VOLUME,
    STORAGE_REST_VOLUMES,
};

/// (name, value in this crate, value on the wire)
const WIRE: &[(&str, &str, &str)] = &[
    ("storageRESTVersion", STORAGE_REST_VERSION, "v63"),
    ("storageRESTMethodHealth", STORAGE_REST_METHOD_HEALTH, "/health"),
    ("storageRESTMethodAppendFile", STORAGE_REST_METHOD_APPEND_FILE, "/afile"),
    ("storageRESTMethodCreateFile", STORAGE_REST_METHOD_CREATE_FILE, "/cfile"),
    ("storageRESTMethodWriteAll", STORAGE_REST_METHOD_WRITE_ALL, "/wall"),
    ("storageRESTMethodReadVersion", STORAGE_REST_METHOD_READ_VERSION, "/rver"),
    ("storageRESTMethodReadXL", STORAGE_REST_METHOD_READ_XL, "/rxl"),
    ("storageRESTMethodReadAll", STORAGE_REST_METHOD_READ_ALL, "/rall"),
    ("storageRESTMethodReadFile", STORAGE_REST_METHOD_READ_FILE, "/rfile"),
    ("storageRESTMethodReadFileStream", STORAGE_REST_METHOD_READ_FILE_STREAM, "/rfilest"),
    ("storageRESTMethodListDir", STORAGE_REST_METHOD_LIST_DIR, "/ls"),
    ("storageRESTMethodDeleteVersions", STORAGE_REST_METHOD_DELETE_VERSIONS, "/dvers"),
    ("storageRESTMethodRenameFile", STORAGE_REST_METHOD_RENAME_FILE, "/rfile"),
    ("storageRESTMethodVerifyFile", STORAGE_REST_METHOD_VERIFY_FILE, "/vfile"),
    ("storageRESTMethodStatInfoFile", STORAGE_REST_METHOD_STAT_INFO_FILE, "/sfile"),
    ("storageRESTMethodCleanAbandoned", STORAGE_REST_METHOD_CLEAN_ABANDONED, "/cln"),
    ("storageRESTMethodDeleteBulk", STORAGE_REST_METHOD_DELETE_BULK, "/dblk"),
    ("storageRESTMethodReadParts", STORAGE_REST_METHOD_READ_PARTS, "/rps"),
    ("storageRESTVolume", STORAGE_REST_VOLUME, "vol"),
    ("storageRESTVolumes", STORAGE_REST_VOLUMES, "vols"),
    ("storageRESTDirPath", STORAGE_REST_DIR_PATH, "dpath"),
    ("storageRESTFilePath", STORAGE_REST_FILE_PATH, "fp"),
    ("storageRESTVersionID", STORAGE_REST_VERSION_ID, "vid"),
    ("storageRESTHealing", STORAGE_REST_HEALING, "heal"),
    ("storageRESTTotalVersions", STORAGE_REST_TOTAL_VERSIONS, "tvers"),
    ("storageRESTSrcVolume", STORAGE_REST_SRC_VOLUME, "svol"),
    ("storageRESTSrcPath", STORAGE_REST_SRC_PATH, "spath"),
    ("storageRESTDstVolume", STORAGE_REST_DST_VOLUME, "dvol"),
    ("storageRESTDstPath", STORAGE_REST_DST_PATH, "dpath"),
    ("storageRESTOffset", STORAGE_REST_OFFSET, "offset"),
    ("storageRESTLength", STORAGE_REST_LENGTH, "length"),
    ("storageRESTCount", STORAGE_REST_COUNT, "count"),
    ("storageRESTBitrotAlgo", STORAGE_REST_BITROT_ALGO, "balg"),
    ("storageRESTBitrotHash", STORAGE_REST_BITROT_HASH, "bhash"),
    ("storageRESTDiskID", STORAGE_REST_DISK_ID, "did"),
    ("storageRESTForceDelete", STORAGE_REST_FORCE_DELETE, "fdel"),
    ("storageRESTGlob", STORAGE_REST_GLOB, "glob"),
    ("storageRESTMetrics", STORAGE_REST_METRICS, "metrics"),
    ("storageRESTDriveQuorum", STORAGE_REST_DRIVE_QUORUM, "dquorum"),
    ("storageRESTOrigVolume", STORAGE_REST_ORIG_VOLUME, "ovol"),
    ("storageRESTInclFreeVersions", STORAGE_REST_INCL_FREE_VERSIONS, "incl-fv"),
    ("storageRESTRange", STORAGE_REST_RANGE, "rng"),
    ("storageRESTVersionPrefix", STORAGE_REST_VERSION_PREFIX, "/v63"),
    ("storageRESTPrefix", STORAGE_REST_PREFIX, "/minio/storage"),
];

fn wire_table() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    WIRE.iter().copied()
}

#[test]
fn every_storage_constant_has_its_wire_value() {
    for (name, actual, wire) in wire_table() {
        assert_eq!(actual, wire, "{name}");
    }
}

#[test]
fn storage_version_and_prefixes_compose() {
    assert_eq!(STORAGE_REST_VERSION, "v63");
    assert_eq!(STORAGE_REST_VERSION_PREFIX, format!("/{STORAGE_REST_VERSION}"));
    assert_eq!(STORAGE_REST_PREFIX, "/minio/storage");
}

#[test]
fn storage_route_suffixes_are_slash_prefixed() {
    for (name, actual, _) in wire_table().into_iter().filter(|(n, _, _)| n.starts_with("storageRESTMethod")) {
        assert!(actual.starts_with('/'), "{name} = {actual}");
    }
}

#[test]
fn storage_go_aliases_keep_sharing_values() {
    // Go reuses "/rfile" for RenameFile and ReadFile, "dpath" for DirPath and DstPath: both must keep working.
    assert_eq!(STORAGE_REST_METHOD_RENAME_FILE, STORAGE_REST_METHOD_READ_FILE);
    assert_eq!(STORAGE_REST_DST_PATH, STORAGE_REST_DIR_PATH);
}

#[test]
fn storage_method_and_query_names_are_unique_apart_from_the_go_aliases() {
    let mut seen = std::collections::HashMap::new();
    for (name, actual, _) in wire_table().into_iter().filter(|(n, _, _)| n.starts_with("storageRESTMethod")) {
        seen.entry(actual).or_insert_with(Vec::new).push(name);
    }
    let dups: Vec<_> = seen.values().filter(|names| names.len() > 1).collect();
    assert_eq!(dups, vec![&vec!["storageRESTMethodReadFile", "storageRESTMethodRenameFile"]]);
}
