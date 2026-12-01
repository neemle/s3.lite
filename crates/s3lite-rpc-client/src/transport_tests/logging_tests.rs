use std::any::Any;
use std::sync::{Arc, Mutex};

use s3lite_admin_types::logger::log::Entry;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_logger::internal::logger;
use s3lite_logger::internal::logger::target::loggertypes::{TARGET_HTTP, TargetStats, TargetType};

use crate::logging::peers_log_if;

const REQUEST: &str = "rpc-client-unit-peer-logging";

#[derive(Default)]
struct PeerLog(Mutex<Vec<Entry>>);

#[async_trait::async_trait]
impl logger::Target for PeerLog {
    fn string(&self) -> String {
        "peer log recorder".into()
    }
    fn endpoint(&self) -> String {
        String::new()
    }
    fn stats(&self) -> TargetStats {
        TargetStats::default()
    }
    async fn initialize(&self, _: &Ctx) -> anyhow::Result<()> {
        Ok(())
    }
    fn is_online(&self, _: &Ctx) -> bool {
        true
    }
    fn cancel(&self) {}
    fn type_(&self) -> TargetType {
        TARGET_HTTP
    }
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn deliver_entry(&self, _: &Ctx, entry: &dyn Any) -> anyhow::Result<()> {
        if let Some(entry) = entry.downcast_ref::<Entry>()
            && entry.request_id == REQUEST
        {
            self.0.lock().unwrap().push(entry.clone());
        }
        Ok(())
    }
}

#[tokio::test]
async fn peer_logging_suppresses_disconnects_and_reports_other_peer_errors() {
    let recorder = Arc::new(PeerLog::default());
    let target: Arc<dyn logger::Target> = recorder.clone();
    logger::add_system_target(&Ctx::background(), target.clone())
        .await
        .unwrap();
    let _registration = scopeguard::guard(target, |target| {
        logger::SYSTEM_TARGETS
            .mu
            .write()
            .retain(|current| !Arc::ptr_eq(current, &target));
    });
    let mut request = logger::ReqInfo::default();
    request.request_id = REQUEST.into();
    let ctx = logger::set_req_info(&Ctx::background(), request);

    peers_log_if(&ctx, Some(&grid::err_disconnected()), &[]);
    peers_log_if(&ctx, None::<&anyhow::Error>, &[]);
    peers_log_if(&ctx, Some(&anyhow::anyhow!("peer refused to reload tier config")), &[]);

    let entries = recorder.0.lock().unwrap();
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.api.as_ref().unwrap().name, "SYSTEM.peers");
    let message = entry
        .trace
        .as_ref()
        .map_or(entry.message.as_str(), |trace| trace.message.as_str());
    assert!(message.contains("peer refused to reload tier config"), "{message}");
}
