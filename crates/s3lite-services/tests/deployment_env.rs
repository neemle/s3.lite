//! What the environment of the process decides once: a process that runs in a pod is orchestrated, names its orchestration in
//! the user agent, and prints its bootstrap events when the debug log is on. This binary has the one test, which sets the
//! variables before anything reads them (the answers are kept for the life of the process).
use s3lite_services::cmd::*;

#[tokio::test]
async fn a_process_in_a_pod_with_the_debug_log_on_is_orchestrated_and_prints_its_start() {
    for (name, value) in [
        ("_S3LITE_SERVER_DEBUG", "on"),
        ("KUBERNETES_SERVICE_HOST", "10.0.0.1"),
        ("S3LITE_OPERATOR_VERSION", "4.1"),
        ("S3LITE_VSPHERE_PLUGIN_VERSION", "2.2"),
    ] {
        s3lite_kernel::pkg::envname::override_var(name, Some(value));
    }
    assert!(*SERVER_DEBUG_LOG, "the debug switch is read from the environment");
    assert!(*ORCHESTRATED, "a pod is an orchestrated deployment");
    assert!(is_kubernetes());

    let agent = get_user_agent("erasure");
    assert!(agent.contains("; kubernetes"), "{agent}");
    assert!(agent.contains(" operator-4.1 vsphere-plugin-2.2"), "{agent}");

    let app = AppState::new();
    bootstrap_trace_msg(&app, "the debug log shows this event");
    assert_eq!(bootstrap_trace(&app, "and this one", async { 5 }).await, 5);
    let messages: Vec<String> = app.tele.bootstrap_tracer.events().into_iter().map(|event| event.message).collect();
    assert_eq!(messages.len(), 2);
    assert!(messages[0].ends_with(" the debug log shows this event"), "{messages:?}");
    assert!(messages[1].contains(" and this one (duration: "), "{messages:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_that_is_saved_is_told_to_the_debug_log() {
    s3lite_kernel::pkg::envname::override_var("_S3LITE_SERVER_DEBUG", Some("on"));
    let server = s3lite_testkit::services_server::TestServer::start("debug-report").await;
    let request = BatchJobRequest { id: "job-debug".into(), expire: Some(BatchJobExpire::default()), ..Default::default() };
    let mut info = BatchJobInfo { job_id: "job-debug".into(), job_type: request.type_().to_string(), ..Default::default() };

    info.update_after(&s3lite_ctx::Ctx::background(), &*server.objects(), std::time::Duration::ZERO, &request).await.expect("the report is saved");

    assert!(*SERVER_DEBUG_LOG);
}
