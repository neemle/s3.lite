//! The operator calls of site replication (`/api/v1/site-replication`): add, remove, edit, info, status and resync. The
//! calls between the sites are the gRPC service of `s3lite-sitepb` (`api_v1::site_rpc`).
use super::super::rest_kit::{AdminCall, AdminErr, AdminResult};
use super::super::*;
use crate::admin_types;
use crate::pkg::policy;
use crate::prelude::*;

/// The largest body of an operator call.
const MAX_BODY: usize = 4 << 20;

/// The JSON document of the body of a call; a malformed one is an invalid request.
pub async fn json_body<T: serde::de::DeserializeOwned>(call: &mut AdminCall) -> std::result::Result<T, AdminErr> {
    let body = call.body(MAX_BODY).await?;
    serde_json::from_slice(&body).map_err(|error| call.fail_err(&err_sr_invalid_request(error)))
}

/// The error reply of a failed operation, which is logged as well.
fn failed(call: &AdminCall, err: &Error) -> AdminErr {
    admin_log_if(&call.ctx, err, &[]);
    call.fail_err(err)
}

/// The options of a status call: what the query asks for, everything of the replicated state when it asks for nothing.
pub(crate) fn sr_status_options(form: impl Fn(&str) -> String) -> admin_types::SRStatusOptions {
    let flag = |key: &str| form(key) == "true";
    let options = admin_types::SRStatusOptions {
        buckets: flag("buckets"),
        policies: flag("policies"),
        groups: flag("groups"),
        users: flag("users"),
        ilm_expiry_rules: flag("ilm-expiry-rules"),
        peer_state: flag("peer-state"),
        entity: admin_types::get_sr_entity_type(&form("entity")),
        entity_value: form("entityvalue"),
        show_deleted: flag("showDeleted"),
        metrics: flag("metrics"),
    };
    // default options to all if status options are unset for backward compatibility
    if options == admin_types::SRStatusOptions::default() {
        return admin_types::SRStatusOptions { buckets: true, users: true, policies: true, groups: true, ilm_expiry_rules: true, ..options };
    }
    options
}

impl AdminAPIHandlers {
    // SiteReplicationAdd - PUT /api/v1/site-replication
    pub async fn site_replication_add(&self, mut call: AdminCall) -> AdminResult {
        call.auth(policy::SITE_REPLICATION_ADD_ACTION).await?;
        let sites: Vec<admin_types::PeerSite> = json_body(&mut call).await?;
        let options = admin_types::SRAddOptions { replicate_ilm_expiry: call.form("replicateILMExpiry") == "true" };
        let status = self.app.repl.site_replication_sys.add_peer_clusters(&self.app.repl, sites, options).await.map_err(|error| failed(&call, &error))?;
        call.ok_json(&status)
    }

    // SiteReplicationRemove - DELETE /api/v1/site-replication
    pub async fn site_replication_remove(&self, mut call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::SITE_REPLICATION_REMOVE_ACTION).await?;
        let request: admin_types::SRRemoveReq = json_body(&mut call).await?;
        let status = self.app.repl.site_replication_sys.remove_peer_cluster(&self.app.repl, &object_api, request).await.map_err(|error| failed(&call, &error))?;
        call.ok_json(&status)
    }

    // SiteReplicationInfo - GET /api/v1/site-replication
    pub async fn site_replication_info(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::SITE_REPLICATION_INFO_ACTION).await?;
        let info = self.app.repl.site_replication_sys.get_cluster_info().await.map_err(|error| call.fail_err(&error))?;
        call.ok_json(&info)
    }

    // SiteReplicationStatus - GET /api/v1/site-replication/status
    pub async fn site_replication_status(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::SITE_REPLICATION_INFO_ACTION).await?;
        let options = sr_status_options(|key| call.form(key));
        let mut info = self.app.repl.site_replication_sys.site_replication_status(&self.app.repl, &object_api, options).await.map_err(|error| call.fail_err(&error))?;
        // Report the ILMExpiryStats only if at least one site has replication of ILM expiry enabled
        if !info.sites.values().any(|site| site.replicate_ilm_expiry) {
            // explicitly send nil for ILMExpiryStats
            info.ilm_expiry_stats = admin_types::gomap::GoMap::nil();
        }
        call.ok_json(&info)
    }

    // SiteReplicationEdit - PUT /api/v1/site-replication/edit
    pub async fn site_replication_edit(&self, mut call: AdminCall) -> AdminResult {
        call.auth(policy::SITE_REPLICATION_ADD_ACTION).await?;
        let site: admin_types::PeerInfo = json_body(&mut call).await?;
        let options = admin_types::SREditOptions { disable_ilm_expiry_replication: call.form("disableILMExpiryReplication") == "true", enable_ilm_expiry_replication: call.form("enableILMExpiryReplication") == "true" };
        let status = self.app.repl.site_replication_sys.edit_peer_cluster(&self.app.repl, site, options).await.map_err(|error| failed(&call, &error))?;
        call.ok_json(&status)
    }

    // SiteReplicationResyncOp - POST /api/v1/site-replication/resync/{operation}
    pub(crate) async fn site_replication_resync_op(&self, mut call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::SITE_REPLICATION_RESYNC_ACTION).await?;
        let peer: admin_types::PeerInfo = json_body(&mut call).await?;
        let sys = &self.app.repl.site_replication_sys;
        let op = admin_types::SiteResyncOp::from(call.var("operation"));
        let status = if op == admin_types::SITE_RESYNC_START {
            sys.start_resync(&self.app.repl, &object_api, peer).await
        } else if op == admin_types::SITE_RESYNC_CANCEL {
            sys.cancel_resync(&self.app.repl, &object_api, peer).await
        } else {
            Err(err_sr_invalid_request(anyhow::Error::new(RequestError::InvalidArgument)))
        };
        call.ok_json(&status.map_err(|err| call.fail_err(&err))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> String {
        move |key| pairs.iter().find(|(k, _)| *k == key).map(|(_, value)| value.to_string()).unwrap_or_default()
    }

    #[test]
    fn a_status_call_without_options_asks_for_the_whole_replicated_state() {
        let options = sr_status_options(query(&[]));
        assert!(options.buckets && options.users && options.policies && options.groups && options.ilm_expiry_rules);
        assert!(!options.peer_state && !options.metrics && !options.show_deleted);
    }

    #[test]
    fn a_status_call_gets_what_it_asks_for_and_no_more() {
        let options = sr_status_options(query(&[("users", "true"), ("peer-state", "true"), ("entity", "user"), ("entityvalue", "alice")]));
        assert!(options.users && options.peer_state);
        assert!(!options.buckets && !options.policies && !options.groups && !options.ilm_expiry_rules);
        assert_eq!((options.entity.as_str(), options.entity_value.as_str()), ("user", "alice"));
    }

    #[test]
    fn only_the_word_true_switches_an_option_on() {
        let options = sr_status_options(query(&[("buckets", "1"), ("users", "TRUE"), ("groups", "true")]));
        assert!(options.groups && !options.buckets && !options.users);
    }
}
