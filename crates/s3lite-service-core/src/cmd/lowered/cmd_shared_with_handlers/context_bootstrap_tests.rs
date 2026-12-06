use super::*;
use crate::cmd::SRV_UA_NAME;
use anyhow::anyhow;
use s3lite_types::cmd::{BucketNotFound, ObjectNotFound};
use s3lite_types::reloc::erasure::CopyObjectPlan;

#[test]
fn debug_bootstrap_messages_go_to_the_log_only_when_debug_logging_is_enabled() {
    let mut output = Vec::new();
    print_bootstrap_debug(&mut output, false, "loading drive configuration");
    assert!(output.is_empty());

    print_bootstrap_debug(&mut output, true, "loading drive configuration");
    let line = String::from_utf8(output).unwrap();
    let (time, message) = line.split_once("  bootstrap:  ").unwrap();
    assert!(chrono::DateTime::parse_from_rfc3339(time).is_ok());
    assert_eq!(message, "loading drive configuration\n");
}

#[test]
fn copy_metadata_reuses_the_source_data_only_when_the_copy_plan_allows_it() {
    let version = "a9d640a2-c379-470d-acec-6c3560c1c51d";
    let source = ObjectOptions {
        version_id: version.into(),
        ..Default::default()
    };
    let same_version = ObjectOptions {
        version_id: version.into(),
        versioned: true,
        ..Default::default()
    };
    assert!(copy_rewrites_object_data(false, &source, &same_version));
    assert!(!copy_rewrites_object_data(true, &source, &same_version));

    let rewritten = ObjectOptions {
        copy_plan: Some(Arc::new(CopyObjectPlan {
            rewrite: true,
            ..Default::default()
        })),
        ..same_version.clone()
    };
    assert!(copy_rewrites_object_data(true, &source, &rewritten));

    let unversioned = ObjectOptions::default();
    assert!(!copy_rewrites_object_data(true, &unversioned, &unversioned));
    assert!(copy_rewrites_object_data(true, &source, &unversioned));
    let versioned = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    assert!(!copy_rewrites_object_data(true, &source, &versioned));
    assert!(copy_rewrites_object_data(true, &unversioned, &versioned));

    let other_version = ObjectOptions {
        version_id: "774db276-f460-4055-b0c5-d3751b6cb253".into(),
        ..versioned
    };
    assert!(!copy_rewrites_object_data(true, &source, &other_version));
}

#[test]
fn startup_retries_unready_subsystems_and_transient_storage_failures() {
    for error in [
        anyhow::Error::new(PeerError::ServerNotInitialized),
        anyhow!("Server not initialized, please try again"),
        anyhow::Error::new(StorageError::DiskNotFound),
        anyhow::Error::new(ConfigError::NotFound),
        anyhow!("context deadline exceeded"),
        anyhow::Error::new(ErasureError::WriteQuorum),
        anyhow::Error::new(ErasureError::ReadQuorum),
        anyhow!("unexpected EOF"),
        anyhow::Error::new(InsufficientReadQuorum::default()),
        anyhow::Error::new(InsufficientWriteQuorum::default()),
        anyhow::Error::new(ObjectNotFound::default()),
        anyhow::Error::new(BucketNotFound::default()),
        anyhow!("i/o timeout"),
    ] {
        assert!(config_retriable_errors(Some(&error)), "{error}");
    }
    assert!(!config_retriable_errors(None));
    assert!(!config_retriable_errors(Some(&anyhow!("invalid configuration file"))));
}

#[test]
fn startup_retries_read_quorum_errors_reported_together_for_several_iam_documents() {
    let bucket = s3lite_kernel::domain::kernel::sysdirs::SysDirs::standard().meta().to_owned();
    let failures = ["config/iam/policies/backup/policy.json", "config/iam/policies/audit/policy.json"]
        .map(|object| Some(anyhow::Error::new(InsufficientReadQuorum { bucket: bucket.clone(), object: object.into(), ..Default::default() })));
    let joined = s3lite_errkit::ErrorSet::join(failures).unwrap();
    assert!(config_retriable_errors(Some(&joined)));
}

#[test]
fn site_tagging_recognizes_missing_objects_and_versions_without_hiding_other_failures() {
    let remote_error = |code: &str| {
        anyhow::Error::new(s3client::ErrorResponse {
            code: code.into(),
            ..Default::default()
        })
    };
    assert!(is_remote_tagging_not_found(Some(&remote_error("NoSuchKey"))));
    assert!(is_remote_tagging_not_found(Some(&remote_error("NoSuchVersion"))));
    assert!(!is_remote_tagging_not_found(Some(&remote_error("AccessDenied"))));
    assert!(!is_remote_tagging_not_found(None));
}

#[test]
fn listing_tokens_keep_the_node_suffix_only_when_it_can_be_read() {
    assert_eq!(parse_request_token(""), (String::new(), -1));
    assert_eq!(parse_request_token("opaque-token"), ("opaque-token".into(), -1));
    assert_eq!(parse_request_token("opaque-token:3"), ("opaque-token".into(), 3));
    assert_eq!(
        parse_request_token("opaque-token:west"),
        ("opaque-token:west".into(), -1)
    );
}

#[test]
fn stored_multipart_checksums_report_the_base_algorithm_and_record_presence() {
    assert_eq!(multipart_checksum_type(&HashMap::new()), (hash::CHECKSUM_NONE, false));
    let full_object = HashMap::from([
        (hash::SRV_MULTIPART_CHECKSUM.get().into(), "CRC32C".into()),
        (hash::SRV_MULTIPART_CHECKSUM_TYPE.get().into(), "FULL_OBJECT".into()),
    ]);
    assert_eq!(multipart_checksum_type(&full_object), (hash::CHECKSUM_CRC32_C, true));
    let unknown = HashMap::from([(hash::SRV_MULTIPART_CHECKSUM.get().into(), "unknown".into())]);
    let (algorithm, present) = multipart_checksum_type(&unknown);
    assert!(present);
    assert!(!algorithm.is_set());
}

#[test]
fn the_update_user_agent_names_the_build_platform_and_deployment_mode() {
    let agent = get_user_agent("standalone");
    let prefix = format!(
        "{SRV_UA_NAME} ({}; {}; standalone",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    assert!(agent.starts_with(&prefix));
    assert!(agent.contains(&format!(" {VERSION} {RELEASE_TAG} {COMMIT_ID}")));
    assert!(agent.ends_with(')'));
}

#[test]
fn deployment_versions_appear_only_for_the_active_orchestrator() {
    use s3lite_kernel::pkg::envname::{drop_override, override_var};

    let keys = [
        "KUBERNETES_SERVICE_HOST",
        "MESOS_CONTAINER_NAME",
        "MARATHON_APP_LABEL_DCOS_PACKAGE_VERSION",
        "S3LITE_OPERATOR_VERSION",
        "S3LITE_VSPHERE_PLUGIN_VERSION",
        "S3LITE_PCF_TILE_VERSION",
    ];
    let _restore = scopeguard::guard(keys, |keys| keys.into_iter().for_each(drop_override));
    let labels = std::env::temp_dir().join(format!("s3lite-user-agent-{}", uuid::Uuid::new_v4()));
    std::fs::write(&labels, b"helm.sh/chart=\"s3lite-5.3.1\"\n").unwrap();
    let labels = scopeguard::guard(labels, |path| { let _ = std::fs::remove_file(path); });

    override_var("KUBERNETES_SERVICE_HOST", Some("10.96.0.1"));
    override_var("MESOS_CONTAINER_NAME", None);
    override_var("S3LITE_OPERATOR_VERSION", Some("7.0.1"));
    override_var("S3LITE_VSPHERE_PLUGIN_VERSION", Some("2.0.1"));
    override_var("S3LITE_PCF_TILE_VERSION", None);
    let mut agent = UserAgent::default();
    agent.push_platform("");
    assert!(agent.text.contains("; kubernetes"));
    let mut versions = UserAgent::default();
    versions.push_orchestration_versions(labels.to_str().unwrap());
    assert!(versions.text.starts_with(" helm-s3lite-5.3.1 operator-7.0.1 vsphere-plugin-2.0.1"));
    let mut without_labels = UserAgent::default();
    without_labels.push_orchestration_versions(&format!("{}.missing", labels.to_str().unwrap()));
    assert_eq!(without_labels.text, " operator-7.0.1 vsphere-plugin-2.0.1");
    override_var("S3LITE_OPERATOR_VERSION", Some(""));
    let mut standalone_chart = UserAgent::default();
    standalone_chart.push_orchestration_versions(labels.to_str().unwrap());
    assert_eq!(standalone_chart.text, " helm-s3lite-5.3.1 vsphere-plugin-2.0.1");
    let mut autodetected = UserAgent::default();
    autodetected.push_platform("");
    assert!(autodetected.text.contains("; kubernetes"));
    assert!(!autodetected.text.contains("; standalone"));

    override_var("KUBERNETES_SERVICE_HOST", None);
    override_var("MESOS_CONTAINER_NAME", Some("production.s3lite"));
    override_var("MARATHON_APP_LABEL_DCOS_PACKAGE_VERSION", Some("1.3.0"));
    let mut versions = UserAgent::default();
    versions.push_orchestration_versions(labels.to_str().unwrap());
    assert!(versions.text.starts_with(" universe-1.3.0"));
    assert!(!versions.text.contains("helm-"));

    override_var("MESOS_CONTAINER_NAME", None);
    override_var("S3LITE_PCF_TILE_VERSION", Some("2.1.0"));
    let mut versions = UserAgent::default();
    versions.push_orchestration_versions(labels.to_str().unwrap());
    assert_eq!(versions.text, " pcf-tile-2.1.0");
}

#[test]
fn update_telemetry_omits_unavailable_cpu_information() {
    let mut agent = UserAgent::default();
    agent.push_cpu(None);
    assert!(agent.text.is_empty());

    agent.push_cpu(Some(host_stats::CpuModel {
        total_cpus: 2,
        total_cores: 8,
        vendor: "GenuineIntel".into(),
        family: "6".into(),
        model: "85".into(),
        stepping: "7".into(),
        model_name: "Intel Xeon".into(),
    }));
    assert_eq!(agent.text, " CPU (total_cpus:2, total_cores:8; vendor:GenuineIntel; family:6; model:85; stepping:7; model_name:Intel Xeon)");
}

#[tokio::test]
async fn bootstrap_traces_retain_early_messages_and_stream_later_work() {
    let app = crate::cmd::AppState::new();
    *app.cells.rt.local_node_name.write() = "storage-west.example.test:9000".into();
    bootstrap_trace_msg(&app, "opening local drives");
    let result = bootstrap_trace(&app, "loading bucket configuration", std::future::ready(3)).await;
    assert_eq!(result, 3);

    let cancel = tokio_util::sync::CancellationToken::new();
    let (tx, mut rx) = tokio::sync::mpsc::channel(2);
    app.tele
        .trace
        .subscribe(admin_types::TRACE_BOOTSTRAP, tx, cancel.clone(), None)
        .unwrap();
    bootstrap_trace_msg(&app, "listening for requests");
    let result = bootstrap_trace(&app, "publishing node status", std::future::ready(4)).await;
    assert_eq!(result, 4);

    let first = rx.try_recv().unwrap();
    let second = rx.try_recv().unwrap();
    assert_eq!(first.node_name, "storage-west.example.test:9000");
    assert!(first.message.ends_with("listening for requests"));
    assert!(second.message.contains("publishing node status (duration:"));
    let recorded = app.tele.bootstrap_tracer.events();
    assert_eq!(recorded.len(), 4);
    assert!(recorded[0].message.ends_with("opening local drives"));
    assert!(recorded[1].message.contains("loading bucket configuration (duration:"));
    cancel.cancel();
}

#[test]
fn detached_work_retains_request_information_without_inheriting_cancellation() {
    let parent = logger::set_req_info(
        &Ctx::background().child(),
        Arc::new(logger::ReqInfo {
            api: "CompleteMultipartUpload".into(),
            ..Default::default()
        }),
    );
    let detached = bg_context(&parent);
    parent.cancel();

    assert!(parent.is_cancelled());
    assert!(!detached.is_cancelled());
    assert_eq!(logger::request_info(&detached).api, "CompleteMultipartUpload");
}

#[test]
fn lifecycle_callers_only_see_a_server_after_it_is_registered() {
    let app = crate::cmd::AppState::new();
    assert!(new_http_server_of(&app.infra, &app.life).is_none());
    let server = Arc::new(xhttp::new_server(vec!["127.0.0.1:9000".into()]));
    *app.life.http_server.write() = Some(server.clone());
    assert!(Arc::ptr_eq(
        &new_http_server_of(&app.infra, &app.life).unwrap(),
        &server
    ));
}
