//! Storage REST route constants.
//! The literals are the values of the Go build (go-src cmd/storage-rest-common.go), copied at port time; a change is a wire break.
use s3lite_rpc_proto::cmd::*;

/// (name, value in this crate, value on the wire)
const WIRE: &[(&str, &str, &str)] = &[
    ("storageRESTVersion", storageRESTVersion, "v63"),
    ("storageRESTMethodHealth", storageRESTMethodHealth, "/health"),
    ("storageRESTMethodAppendFile", storageRESTMethodAppendFile, "/afile"),
    ("storageRESTMethodCreateFile", storageRESTMethodCreateFile, "/cfile"),
    ("storageRESTMethodWriteAll", storageRESTMethodWriteAll, "/wall"),
    ("storageRESTMethodReadVersion", storageRESTMethodReadVersion, "/rver"),
    ("storageRESTMethodReadXL", storageRESTMethodReadXL, "/rxl"),
    ("storageRESTMethodReadAll", storageRESTMethodReadAll, "/rall"),
    ("storageRESTMethodReadFile", storageRESTMethodReadFile, "/rfile"),
    ("storageRESTMethodReadFileStream", storageRESTMethodReadFileStream, "/rfilest"),
    ("storageRESTMethodListDir", storageRESTMethodListDir, "/ls"),
    ("storageRESTMethodDeleteVersions", storageRESTMethodDeleteVersions, "/dvers"),
    ("storageRESTMethodRenameFile", storageRESTMethodRenameFile, "/rfile"),
    ("storageRESTMethodVerifyFile", storageRESTMethodVerifyFile, "/vfile"),
    ("storageRESTMethodStatInfoFile", storageRESTMethodStatInfoFile, "/sfile"),
    ("storageRESTMethodCleanAbandoned", storageRESTMethodCleanAbandoned, "/cln"),
    ("storageRESTMethodDeleteBulk", storageRESTMethodDeleteBulk, "/dblk"),
    ("storageRESTMethodReadParts", storageRESTMethodReadParts, "/rps"),
    ("storageRESTVolume", storageRESTVolume, "vol"),
    ("storageRESTVolumes", storageRESTVolumes, "vols"),
    ("storageRESTDirPath", storageRESTDirPath, "dpath"),
    ("storageRESTFilePath", storageRESTFilePath, "fp"),
    ("storageRESTVersionID", storageRESTVersionID, "vid"),
    ("storageRESTHealing", storageRESTHealing, "heal"),
    ("storageRESTTotalVersions", storageRESTTotalVersions, "tvers"),
    ("storageRESTSrcVolume", storageRESTSrcVolume, "svol"),
    ("storageRESTSrcPath", storageRESTSrcPath, "spath"),
    ("storageRESTDstVolume", storageRESTDstVolume, "dvol"),
    ("storageRESTDstPath", storageRESTDstPath, "dpath"),
    ("storageRESTOffset", storageRESTOffset, "offset"),
    ("storageRESTLength", storageRESTLength, "length"),
    ("storageRESTCount", storageRESTCount, "count"),
    ("storageRESTBitrotAlgo", storageRESTBitrotAlgo, "balg"),
    ("storageRESTBitrotHash", storageRESTBitrotHash, "bhash"),
    ("storageRESTDiskID", storageRESTDiskID, "did"),
    ("storageRESTForceDelete", storageRESTForceDelete, "fdel"),
    ("storageRESTGlob", storageRESTGlob, "glob"),
    ("storageRESTMetrics", storageRESTMetrics, "metrics"),
    ("storageRESTDriveQuorum", storageRESTDriveQuorum, "dquorum"),
    ("storageRESTOrigVolume", storageRESTOrigVolume, "ovol"),
    ("storageRESTInclFreeVersions", storageRESTInclFreeVersions, "incl-fv"),
    ("storageRESTRange", storageRESTRange, "rng"),
    ("storageRESTVersionPrefix", storageRESTVersionPrefix, "/v63"),
    ("storageRESTPrefix", storageRESTPrefix, "/minio/storage"),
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
    assert_eq!(storageRESTVersion, "v63");
    assert_eq!(storageRESTVersionPrefix, format!("/{storageRESTVersion}"));
    assert_eq!(storageRESTPrefix, "/minio/storage");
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
    assert_eq!(storageRESTMethodRenameFile, storageRESTMethodReadFile);
    assert_eq!(storageRESTDstPath, storageRESTDirPath);
}

#[test]
fn storage_method_and_query_names_are_unique_apart_from_the_go_aliases() {
    let mut seen = std::collections::HashMap::new();
    for (name, actual, _) in wire_table().into_iter().filter(|(n, _, _)| n.starts_with("storageRESTMethod")) {
        seen.entry(actual).or_insert_with(Vec::new).push(name);
    }
    let dups: Vec<_> = seen.values().filter(|v| v.len() > 1).collect();
    assert_eq!(dups, vec![&vec!["storageRESTMethodReadFile", "storageRESTMethodRenameFile"]]);
}
