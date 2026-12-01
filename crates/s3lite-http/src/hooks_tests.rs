//! The logging seam of the REST client: process-wide sinks that the root installs at start-up (first call wins), and
//! the behaviour of a sink that panics. This binary has no other test that installs a hook.
use s3lite_ctx::Ctx;
use crate::internal::rest::{rest_log_event, rest_log_once_if, set_log_event_hook, set_log_once_hook};
use std::fmt::Display;
use std::sync::Mutex;

static ONCE: Mutex<Vec<String>> = Mutex::new(Vec::new());
static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn once_sink(_ctx: &Ctx, subsystem: &str, err: &anyhow::Error, id: &str) {
    if err.to_string() == "boom" {
        panic!("boom: sink");
    }
    if id.starts_with("host-") {
        ONCE.lock().unwrap().push(format!("{subsystem}|{err}|{id}"));
    }
}

fn event_sink(_ctx: &Ctx, subsystem: &str, message: &str, args: &[&dyn Display]) {
    let args: Vec<String> = args.iter().map(std::string::ToString::to_string).collect();
    if args.first().is_some_and(|url| url == "http://n:1") {
        EVENTS.lock().unwrap().push(format!("{subsystem}|{message}|{}", args.join(",")));
    }
}

// One test: the hooks are process-wide and "first wins", so the order of the steps is the point.
#[test]
fn sinks_are_installed_once_receive_the_call_and_survive_a_panicking_sink() {
    // without sinks nothing is lost or panics (the text goes to stderr)
    rest_log_once_if(&Ctx::background(), "internodes", &anyhow::anyhow!("early"), "id0");
    rest_log_event(&Ctx::background(), "healthcheck", "Client %s re-connected in %s", &[&"http://n:1", &"2s"]);

    assert!(set_log_once_hook(once_sink), "the first installation wins");
    assert!(!set_log_once_hook(|_, _, _, _| {}), "a second installation is refused");
    assert!(set_log_event_hook(event_sink));
    assert!(!set_log_event_hook(|_, _, _, _| {}));

    rest_log_once_if(&Ctx::background(), "internodes", &anyhow::anyhow!("marked offline"), "host-1");
    rest_log_event(&Ctx::background(), "healthcheck", "Client %s re-connected in %s", &[&"http://n:1", &"2s"]);
    assert_eq!(*ONCE.lock().unwrap(), vec!["internodes|marked offline|host-1".to_string()], "the second hook never ran");
    assert_eq!(*EVENTS.lock().unwrap(), vec!["healthcheck|Client %s re-connected in %s|http://n:1,2s".to_string()]);

    let panic_result = s3lite_testkit::catch_panic(|| rest_log_once_if(&Ctx::background(), "internodes", &anyhow::anyhow!("boom"), "host-2"));
    assert_eq!(panic_result.err().as_deref(), Some("boom: sink"), "a panicking sink reaches the reporting caller");
    rest_log_once_if(&Ctx::background(), "internodes", &anyhow::anyhow!("after"), "host-3");
    assert_eq!(ONCE.lock().unwrap().len(), 2, "the sink is usable after its panic");
}
