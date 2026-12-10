use crate::{
    AppState, HealSchedule, IamReplicationItem, IamRevisionMetrics, ReplState, SiteClient, SiteIamRevisionMetrics,
    SitePeerCredentialHandlers, SitePeerIamHandlers, SitePeerReplicationOperations, SitePeerRpcOperations,
    SiteReplicationAdministration, SiteReplicationDiagnostics, SiteReplicationHealing, SiteReplicationHooks,
    SiteReplicationStartup, SiteReplicationState, SiteReplicationWiring, SiteResyncControl, SrDeps, SrPeerInfo,
    SrState, admin_types, pkg::policy,
};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::{cmd::object_api_interface::MakeBucketOptions, ports::object::ObjectLayer};
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;
use std::{sync::Arc, time::Duration};

struct SiteReport;

s3lite_service_core::impl_hub_any!(SiteReport);

mod site_state_and_hooks;
mod site_peer_and_startup;

pub(super) fn enable_site_replication(app: &AppState) {
    app.repl.site_replication_sys.svc_set(Some(Arc::new(SiteReport)));
}
