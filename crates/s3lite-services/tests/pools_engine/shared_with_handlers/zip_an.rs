use crate::env::*;
use s3lite_services::prelude::*;
use s3lite_services::s3_client as s3client;
use s3lite_admin_types as admin_types;
use anyhow::{Error, anyhow};
use s3lite_services::internal::bucket::lifecycle;
use s3lite_services::pkg::env;
use s3lite_services::internal::hash;
use s3lite_time::Timestamp;
use s3lite_services::cmd::{
    AppState, ExpiryBatch, ILM_INCOMPLETE_ERROR, ORCHESTRATED, ServerHTTPAPIStats,
    ServerHTTPStats, ServerProperties, UserAgent, VERSION, ZipIn, bootstrap_trace,
    bootstrap_trace_msg, bosh_marker_present, bucket_drive_state, config_retriable_errors,
    container_marker_present, copy_rewrites_object_data, delete_object_versions, get_helm_version,
    get_user_agent, heal_bucket_local, host_stats, is_dcos, is_kubernetes, is_pcf_tile,
    is_remote_tagging_not_found, is_source_build, list_buckets_local, make_bucket_local,
    multipart_checksum_type, parse_request_token, prepare_multipart_checksum_reader,
    recreate_missing_bucket, srv_version_to_release_time,
};
use std::sync::Arc;
use s3lite_types::cmd::{BucketOptions, InsufficientReadQuorum, StorageError};
use s3lite_etcd::cmd::ConfigError;
use s3lite_ports::cmd::{DeleteBucketOptions, MARK_DELETE, MakeBucketOptions, ObjectOptions};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete, ObjectV};
use s3lite_types::domain::types::{ErasureError, PeerError};
use std::collections::HashMap;
use s3lite_sysio::fsmode::FileMode;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_admin_types::{TRACE_BOOTSTRAP, TraceInfo};
use crate::object_pool::fixture::TestServer;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::erasure::CopyObjectPlan;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use crate::shared_with_handlers::part_upload::{at, exports_archive, exports_bytes};
use crate::shared_with_handlers::kept_sink::KeptSink;
use crate::shared_with_handlers::closed_sink::ClosedSink;
use crate::shared_with_handlers::failing_source::FailingSource;
use crate::shared_with_handlers::deployment_environment::DeploymentEnvironment;
use crate::shared_with_handlers::temp_file::TempFile;

#[test]
fn the_names_and_sizes_of_a_zip_stream_are_read_back() {
    let mut archive = exports_archive();
    let mut names = archive.names();
    names.sort();
    assert_eq!(names, ["config/", "config/settings.json", "profile.bin"]);
    assert_eq!(archive.size("config/settings.json"), 7);
    assert_eq!(archive.size("profile.bin"), 4);
    assert_eq!(archive.size("absent"), 0, "the size of a missing entry is zero");
}

#[test]
fn the_modes_times_and_content_of_a_zip_stream_are_read_back() {
    let mut archive = exports_archive();
    let mut settings = archive.open("config/settings.json").unwrap();
    assert_eq!(settings.compression(), zip::CompressionMethod::Deflated);
    assert_eq!(settings.unix_mode().unwrap() & 0o777, 0o640);
    let modified = settings.last_modified().unwrap();
    assert_eq!((modified.year(), modified.month(), modified.day(), modified.hour(), modified.minute(), modified.second()), (2023, 11, 14, 22, 13, 20));
    let mut text = String::new();
    settings.read_to_string(&mut text).unwrap();
    assert_eq!(text, "{\"a\":1}");
    drop(settings);

    let directory = archive.open("config/").unwrap();
    assert!(directory.is_dir());
    assert_eq!(directory.unix_mode().unwrap() & 0o777, 0o755);
    drop(directory);

    let mut profile = archive.open("profile.bin").unwrap();
    assert_eq!(profile.unix_mode().unwrap() & 0o777, 0o600);
    let mut content = Vec::new();
    profile.read_to_end(&mut content).unwrap();
    assert_eq!(content, [1, 2, 3, 4]);
}

#[test]
fn a_time_a_zip_cannot_hold_is_stored_as_the_earliest_it_can() {
    let sink = KeptSink::default();
    let mut zip = ZipOut::new(Box::new(sink.clone()));
    let before_dos_epoch = at(0);
    let year_one = Timestamp::default();
    let before_our_era = Timestamp(chrono::DateTime::from_timestamp(-70_000_000_000, 0).unwrap());
    let after_the_last_year = Timestamp(chrono::DateTime::from_timestamp(64_000_000_000, 0).unwrap());
    for (name, time) in [("epoch", before_dos_epoch), ("year-one", year_one), ("bc", before_our_era), ("far-future", after_the_last_year)] {
        zip.add(name, 0o644, time, &mut std::io::empty()).unwrap();
    }
    zip.close().unwrap();
    let mut archive = ZipIn::new(sink.0.lock().clone()).unwrap();
    for name in ["epoch", "year-one", "far-future"] {
        let entry = archive.open(name).unwrap();
        let modified = entry.last_modified().unwrap();
        assert_eq!((modified.year(), modified.month(), modified.day(), modified.hour(), modified.minute(), modified.second()), (1980, 1, 1, 0, 0, 0), "{name}");
    }
    let entry = archive.open("bc").unwrap();
    assert_eq!(entry.last_modified().unwrap().year(), 1980, "a year before the era has no number in a zip: the earliest year is stored");
}

#[test]
fn an_entry_that_is_missing_from_an_uploaded_zip_is_not_found_and_something_else_is_not_a_zip() {
    let sink = KeptSink::default();
    let mut zip = ZipOut::new(Box::new(sink.clone()));
    zip.add("present", 0o644, at(1_700_000_000), &mut std::io::empty()).unwrap();
    zip.close().unwrap();
    let mut archive = ZipIn::new(sink.0.lock().clone()).unwrap();
    assert_eq!(archive.size("present"), 0, "an empty entry");
    let error = archive.open("absent").expect_err("a missing entry is an error");
    assert!(s3lite_errkit::has_io_kind(&error, std::io::ErrorKind::NotFound), "{error:#}");
    assert!(error.to_string().contains("open absent: file does not exist"), "{error:#}");

    assert!(ZipIn::new(b"this is not a zip".to_vec()).is_err());
    assert!(ZipIn::new(Vec::new()).is_err());
}

#[test]
fn an_entry_of_an_uploaded_zip_that_cannot_be_read_is_an_error_that_is_not_a_missing_entry() {
    let mut bytes = exports_bytes();
    assert_eq!(&bytes[..4], b"PK", "the first entry starts with the signature of a local header");
    bytes[..4].copy_from_slice(b"JUNK");
    let mut archive = ZipIn::new(bytes).expect("the central directory is intact");
    let error = archive.open("config/").expect_err("the header of the entry is damaged");
    assert!(!s3lite_errkit::has_io_kind(&error, std::io::ErrorKind::NotFound), "{error:#}");
    assert_eq!(archive.size("config/"), 0, "the size of an entry that cannot be read is zero");
    assert!(archive.open("profile.bin").is_ok(), "the other entries are fine");
}

#[test]
fn a_zip_stream_reports_a_sink_that_fails_and_a_source_that_fails() {
    let mut closed = ZipOut::new(Box::new(ClosedSink));
    assert!(closed.add("dir/", 0o755, at(1_700_000_000), &mut std::io::empty()).is_err(), "a directory entry is written to the sink");
    let mut closed = ZipOut::new(Box::new(ClosedSink));
    assert!(closed.add("file", 0o644, at(1_700_000_000), &mut std::io::Cursor::new(vec![1, 2, 3])).is_err(), "a file entry is written to the sink");
    let mut closed = ZipOut::new(Box::new(ClosedSink));
    assert!(closed.close().is_err(), "the central directory is written to the sink");
    assert!(closed.close().is_ok(), "the archive is gone after the first close, whatever it came to");

    let mut zip = ZipOut::new(Box::new(KeptSink::default()));
    let error = zip.add("file", 0o644, at(1_700_000_000), &mut FailingSource).unwrap_err();
    assert!(s3lite_errkit::has_io_kind(&error, std::io::ErrorKind::ConnectionReset), "{error:#}");
}

fn absent_path(tag: &str) -> String {
    let path = std::env::temp_dir().join(format!("s3lite-shared-{}-{tag}-absent", std::process::id()));
    assert!(!Path::new(&path).exists());
    path.to_str().unwrap().to_string()
}

#[test]
fn the_user_agent_lists_the_orchestration_the_node_is_deployed_by() {
    let labels = TempFile::with("labels-orchestration", b"app=\"storage\"\nchart=\"s3lite-1.2.3\"\n");
    let _environment = DeploymentEnvironment::with(&[
        ("MESOS_CONTAINER_NAME", "container-1"),
        ("MARATHON_APP_LABEL_DCOS_PACKAGE_VERSION", "7.0"),
        ("KUBERNETES_SERVICE_HOST", "10.0.0.1"),
        ("S3LITE_OPERATOR_VERSION", "4.1"),
        ("S3LITE_VSPHERE_PLUGIN_VERSION", "2.2"),
        ("S3LITE_PCF_TILE_VERSION", "3.3"),
    ]);
    let mut everything = UserAgent::default();
    everything.push_orchestration_versions(labels.path());
    assert_eq!(everything.text, " universe-7.0 helm-s3lite-1.2.3 operator-4.1 vsphere-plugin-2.2 pcf-tile-3.3");

    let mut platform = UserAgent::default();
    platform.push_platform("erasure");
    let expected_start = format!("{SRV_UA_NAME} ({}; {}; erasure", std::env::consts::OS, std::env::consts::ARCH);
    assert!(platform.text.starts_with(&expected_start), "{}", platform.text);
    assert!(platform.text.contains("; dcos; kubernetes"), "{}", platform.text);
    assert!(platform.text.contains("; source"), "a development build is a source build: {}", platform.text);
}

#[test]
fn the_user_agent_of_a_node_outside_an_orchestration_has_no_versions_of_one() {
    {
        let _environment = DeploymentEnvironment::with(&[]);
        let mut none = UserAgent::default();
        none.push_orchestration_versions(&absent_path("labels-none"));
        assert_eq!(none.text, "");
    }
    {
        let _environment = DeploymentEnvironment::with(&[("KUBERNETES_SERVICE_HOST", "10.0.0.1"), ("S3LITE_OPERATOR_VERSION", "4.1")]);
        let mut operator_only = UserAgent::default();
        operator_only.push_orchestration_versions(&absent_path("labels-none"));
        assert_eq!(operator_only.text, " operator-4.1", "no chart, no plugin");
    }
    {
        let _environment = DeploymentEnvironment::with(&[("S3LITE_PCF_TILE_VERSION", "3.3")]);
        let mut pcf = UserAgent::default();
        pcf.push_orchestration_versions(&absent_path("labels-none"));
        assert_eq!(pcf.text, " pcf-tile-3.3");
    }
    let _environment = DeploymentEnvironment::with(&[]);
    let mut platform = UserAgent::default();
    platform.push_platform("");
    assert!(platform.text.starts_with(&format!("{SRV_UA_NAME} ({}; {}", std::env::consts::OS, std::env::consts::ARCH)), "{}", platform.text);
    assert!(!platform.text.contains("; dcos") && !platform.text.contains("; kubernetes"), "{}", platform.text);
    assert!(!platform.text.contains(";;") && !platform.text.contains("; ;"), "{}", platform.text);
}

#[test]
fn the_user_agent_describes_the_cpu_when_the_host_names_it() {
    let mut known = UserAgent::default();
    known.push_cpu(Some(host_stats::CpuModel {
        total_cpus: 2,
        total_cores: 8,
        vendor: "GenuineVendor".to_string(),
        family: "6".to_string(),
        model: "85".to_string(),
        stepping: "7".to_string(),
        model_name: "Example CPU".to_string(),
    }));
    assert_eq!(known.text, " CPU (total_cpus:2, total_cores:8; vendor:GenuineVendor; family:6; model:85; stepping:7; model_name:Example CPU)");
    let mut unknown = UserAgent::default();
    unknown.push_cpu(None);
    assert_eq!(unknown.text, "");
}

#[test]
fn the_user_agent_of_the_node_names_the_product_the_mode_and_the_build() {
    let _environment = DeploymentEnvironment::with(&[]);
    let agent = get_user_agent("erasure");
    assert!(agent.starts_with(&format!("{SRV_UA_NAME} (")), "{agent}");
    assert!(agent.contains("; erasure"), "{agent}");
    assert!(agent.contains(&format!(" {VERSION} {RELEASE_TAG} {COMMIT_ID}")), "{agent}");
    assert!(agent.ends_with(')'), "{agent}");
}

#[test]
fn the_helm_chart_version_is_read_from_the_labels_of_the_pod() {
    let quoted = TempFile::with("labels-quoted", b"app=\"storage\"\nchart=\"s3lite-1.2.3\"\nrelease=\"x\"\n");
    assert_eq!(get_helm_version(quoted.path()), "s3lite-1.2.3");
    let bare = TempFile::with("labels-bare", b"chart=s3lite-4.5.6\n");
    assert_eq!(get_helm_version(bare.path()), "s3lite-4.5.6");
    let without_chart = TempFile::with("labels-without-chart", b"app=\"storage\"\nrelease=\"x\"\n");
    assert_eq!(get_helm_version(without_chart.path()), "");
    let empty = TempFile::with("labels-empty", b"");
    assert_eq!(get_helm_version(empty.path()), "");
    let unreadable = TempFile::with("labels-binary", b"\xff\xfe\nchart=\"never-read\"\n");
    assert_eq!(get_helm_version(unreadable.path()), "", "the first line is not text: the file is not read further");
    assert_eq!(get_helm_version(&absent_path("labels-absent")), "", "a node without helm");
    assert_eq!(get_helm_version("/proc/self/labels\0with-a-nul"), "", "a path that cannot be opened is logged and not a chart");
}

#[test]
fn a_container_is_found_by_the_files_of_its_runtime_or_by_the_variables_of_its_image() {
    let marker = TempFile::with("container-marker", b"");
    let absent = absent_path("container-absent");
    {
        let _environment = DeploymentEnvironment::with(&[]);
        assert!(container_marker_present(&[marker.path()]));
        assert!(container_marker_present(&[absent.as_str(), marker.path()]), "the second runtime file is enough");
        assert!(!container_marker_present(&[absent.as_str(), absent.as_str()]), "no file and no variable of the image");
        assert!(!container_marker_present(&[absent.as_str(), "/dev/null/not-a-directory", absent.as_str()]), "the last error is the one that counts: a missing file");
        assert!(!container_marker_present(&[absent.as_str(), "/proc/self/labels\0with-a-nul"]), "a file that cannot be asked about is logged and is no container");
    }
    let _environment = DeploymentEnvironment::with(&[("S3LITE_ACCESS_KEY_FILE", "/run/secrets/access-key")]);
    assert!(container_marker_present(&[absent.as_str(), absent.as_str()]), "the image names its secret files");
    assert!(!container_marker_present(&[absent.as_str(), "/proc/self/labels\0with-a-nul"]), "an error that is not a missing file ends the question");
}

#[test]
fn the_deployments_of_a_node_are_told_by_the_variables_of_the_platform() {
    {
        let _environment = DeploymentEnvironment::with(&[]);
        assert!(!is_dcos() && !is_kubernetes() && !is_pcf_tile());
    }
    let _environment = DeploymentEnvironment::with(&[("MESOS_CONTAINER_NAME", "c"), ("KUBERNETES_SERVICE_HOST", "10.0.0.1"), ("S3LITE_PCF_TILE_VERSION", "3")]);
    assert!(is_dcos() && is_kubernetes() && is_pcf_tile());
    assert!(is_source_build(), "the version of a development build is not a release time");
    assert!(srv_version_to_release_time("2017-09-29T19:16:56Z").is_ok());
    assert!(srv_version_to_release_time(VERSION).is_err());
}

#[test]
fn a_bosh_instance_is_found_by_its_marker_file() {
    let marker = TempFile::with("bosh-marker", b"");
    assert!(bosh_marker_present(marker.path()));
    assert!(!bosh_marker_present(&absent_path("bosh-absent")));
    assert!(!bosh_marker_present("/proc/self/labels\0with-a-nul"), "a file that cannot be asked about is logged and is no instance");
}
