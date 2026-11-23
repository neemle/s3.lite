//! What the environment of the process decides once: a process that runs in a pod is orchestrated, names its orchestration in
//! the user agent, and prints its bootstrap events when the debug log is on. This binary has the one test, which sets the
//! variables before anything reads them (the answers are kept for the life of the process).
use s3lite_service_core::cmd::{
    AppState, ORCHESTRATED, SERVER_DEBUG_LOG, bootstrap_trace, bootstrap_trace_msg, get_user_agent,
    is_kubernetes,
};
use s3lite_service_core::internal::event;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;

#[tokio::test]
async fn a_process_in_a_pod_with_the_debug_log_on_is_orchestrated_and_prints_its_start() {
    // SAFETY: this is the only test of the binary and nothing has read the environment of the deployment yet.
    unsafe {
        std::env::set_var("_S3LITE_SERVER_DEBUG", "on");
        std::env::set_var("KUBERNETES_SERVICE_HOST", "10.0.0.1");
        std::env::set_var("S3LITE_OPERATOR_VERSION", "4.1");
        std::env::set_var("S3LITE_VSPHERE_PLUGIN_VERSION", "2.2");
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
