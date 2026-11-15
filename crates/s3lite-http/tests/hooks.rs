//! The logging seam of the REST client: process-wide sinks that the root installs at start-up (first call wins), and
//! the behaviour of a sink that panics. This binary has no other test that installs a hook.
use s3lite_gostd::vendor::context;
use s3lite_http::internal::rest::{restLogEvent, restLogOnceIf, SetLogEventHook, SetLogOnceHook};
use std::fmt::Display;
use std::sync::Mutex;

static ONCE: Mutex<Vec<String>> = Mutex::new(Vec::new());
static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn once_sink(_ctx: &context::Context, subsystem: &str, err: &anyhow::Error, id: &str) {
    if err.to_string() == "boom" {
        panic!("boom: sink");
    }
    ONCE.lock().unwrap().push(format!("{subsystem}|{err}|{id}"));
}

fn event_sink(_ctx: &context::Context, subsystem: &str, msg: &str, args: &[&dyn Display]) {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    EVENTS.lock().unwrap().push(format!("{subsystem}|{msg}|{}", args.join(",")));
}

// One test: the hooks are process-wide and "first wins", so the order of the steps is the point.
#[test]
fn sinks_are_installed_once_receive_the_call_and_survive_a_panicking_sink() {
    // without sinks nothing is lost or panics (the text goes to stderr)
    restLogOnceIf(&context::Background(), "internodes", &anyhow::anyhow!("early"), "id0");
    restLogEvent(&context::Background(), "healthcheck", "Client %s re-connected in %s", &[&"http://n:1", &"2s"]);

    assert!(SetLogOnceHook(once_sink), "the first installation wins");
    assert!(!SetLogOnceHook(|_, _, _, _| {}), "a second installation is refused");
    assert!(SetLogEventHook(event_sink));
    assert!(!SetLogEventHook(|_, _, _, _| {}));

    restLogOnceIf(&context::Background(), "internodes", &anyhow::anyhow!("marked offline"), "host-1");
    restLogEvent(&context::Background(), "healthcheck", "Client %s re-connected in %s", &[&"http://n:1", &"2s"]);
    assert_eq!(*ONCE.lock().unwrap(), vec!["internodes|marked offline|host-1".to_string()], "the second hook never ran");
    assert_eq!(*EVENTS.lock().unwrap(), vec!["healthcheck|Client %s re-connected in %s|http://n:1,2s".to_string()]);

    let r = s3lite_testkit::catch_panic(|| restLogOnceIf(&context::Background(), "internodes", &anyhow::anyhow!("boom"), "host-2"));
    assert_eq!(r.err().as_deref(), Some("boom: sink"), "a panicking sink reaches the reporting caller");
    restLogOnceIf(&context::Background(), "internodes", &anyhow::anyhow!("after"), "host-3");
    assert_eq!(ONCE.lock().unwrap().len(), 2, "the sink is usable after its panic");
}
