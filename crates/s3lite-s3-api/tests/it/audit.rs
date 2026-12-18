//! The audit log of the front: an entry for every request that went through it, whether an operation answered it or not, and the
//! entry of an object that has more versions than the scanner accepts.
use super::{run, Gateway, Req, Setup};
use async_trait::async_trait;
use http::StatusCode;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::logger::audit::Entry;
use s3lite_services::internal::logger::target::loggertypes::{TargetStats, TargetType, TARGET_CONSOLE};
use s3lite_services::internal::logger::{LogSink, AUDIT_TARGETS};
use std::sync::{Arc, Mutex};

/// An audit target that keeps what it is given.
#[derive(Default)]
struct Capture {
    entries: Mutex<Vec<Entry>>,
}

#[async_trait]
impl LogSink for Capture {
    fn string(&self) -> String {
        "capture".to_string()
    }

    fn endpoint(&self) -> String {
        "memory".to_string()
    }

    fn stats(&self) -> TargetStats {
        TargetStats::default()
    }

    async fn initialize(&self, _ctx: &Ctx) -> anyhow::Result<()> {
        Ok(())
    }

    fn is_online(&self, _ctx: &Ctx) -> bool {
        true
    }

    fn cancel(&self) {}

    fn deliver_entry(&self, _ctx: &Ctx, entry: &dyn std::any::Any) -> anyhow::Result<()> {
        if let Some(entry) = entry.downcast_ref::<Entry>() {
            self.entries.lock().expect("entries").push(entry.clone());
        }
        Ok(())
    }

    fn type_(&self) -> TargetType {
        TARGET_CONSOLE
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The audit targets are process wide: the tests that register one run one after the other.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[test]
fn every_request_of_the_front_leaves_an_audit_entry() {
    run(async {
        let _serial = SERIAL.lock().await;
        let capture = Arc::new(Capture::default());
        let gw = Gateway::start(Setup { faulty: true, ..Setup::bare() }).await;
        AUDIT_TARGETS.set(vec![capture.clone()]);
        let name = gw.bucket_name("audited");
        assert_eq!(Req::put(&name).send(&gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/obj")).body("audited").send(&gw).await.status, StatusCode::OK);
        // a request that is refused before an operation is chosen is audited as well
        let refused = Req::get(&format!("{name}/obj")).user("nobody-at-all", "whatever-secret-key").send(&gw).await;
        assert_eq!(refused.error_code(), "InvalidAccessKeyId", "{}", refused.shown());
        // and an object with more versions than the scanner allows
        gw.state.scanner.scanner_excess_object_versions.store(1, std::sync::atomic::Ordering::SeqCst);
        gw.faulty.clone().expect("a faulty layer").report_versions(3);
        assert_eq!(Req::put(&format!("{name}/many")).body("many").send(&gw).await.status, StatusCode::OK);
        for _ in 0..100 {
            if capture.entries.lock().expect("entries").iter().any(|entry| entry.event == "scanner:manyversions" && entry.api.bucket == name) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        AUDIT_TARGETS.set(Vec::new());
        let entries = capture.entries.lock().expect("entries").clone();
        let put = entries.iter().find(|entry| entry.api.name == "PutObject" && entry.api.bucket == name && entry.api.object == "obj").expect("the put of the object was audited");
        assert_eq!((put.api.bucket.as_str(), put.api.status_code, put.api.input_bytes), (name.as_str(), 200, 7), "{put:?}");
        assert!(entries.iter().any(|entry| entry.api.name == "PutBucket" && entry.api.bucket == name), "the creation of the bucket was audited");
        let denied = entries.iter().find(|entry| entry.api.status_code == 403 && entry.req_path == format!("/{name}/obj")).expect("the refused request was audited");
        assert_eq!(denied.api.name, "Unknown", "{denied:?}");
        let many = entries.iter().find(|entry| entry.event == "scanner:manyversions" && entry.api.bucket == name).expect("the object with many versions was audited");
        let versions: Vec<&str> = many.api.objects.iter().map(|object| object.object_name.as_str()).collect();
        assert_eq!((many.api.bucket.as_str(), versions), (name.as_str(), vec!["many"]), "{many:?}");
    });
}
