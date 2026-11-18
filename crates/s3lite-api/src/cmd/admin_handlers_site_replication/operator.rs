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
pub async fn json_body<T: serde::de::DeserializeOwned>(c: &mut AdminCall) -> std::result::Result<T, AdminErr> {
    let body = c.body(MAX_BODY).await?;
    serde_json::from_slice(&body).map_err(|err| c.fail_err(&err_sr_invalid_request(err)))
}

/// The error reply of a failed operation, which is logged as well.
fn failed(c: &AdminCall, err: &Error) -> AdminErr {
    admin_log_if(&c.ctx, err, &[]);
    c.fail_err(err)
}

/// The options of a status call: what the query asks for, everything of the replicated state when it asks for nothing.
pub(crate) fn sr_status_options(form: impl Fn(&str) -> String) -> admin_types::SRStatusOptions {
    let flag = |key: &str| form(key) == "true";
    let opts = admin_types::SRStatusOptions {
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
    if opts == admin_types::SRStatusOptions::default() {
        return admin_types::SRStatusOptions { buckets: true, users: true, policies: true, groups: true, ilm_expiry_rules: true, ..opts };
    }
    opts
}

impl AdminAPIHandlers {
    // SiteReplicationAdd - PUT /api/v1/site-replication
    pub async fn site_replication_add(&self, mut c: AdminCall) -> AdminResult {
        c.auth(policy::SITE_REPLICATION_ADD_ACTION).await?;
        let sites: Vec<admin_types::PeerSite> = json_body(&mut c).await?;
        let opts = admin_types::SRAddOptions { replicate_ilm_expiry: c.form("replicateILMExpiry") == "true" };
        let status = self.app.repl.site_replication_sys.add_peer_clusters(&self.app.repl, sites, opts).await.map_err(|err| failed(&c, &err))?;
        c.ok_json(&status)
    }

    // SiteReplicationRemove - DELETE /api/v1/site-replication
    pub async fn site_replication_remove(&self, mut c: AdminCall) -> AdminResult {
        let (object_api, _) = c.auth(policy::SITE_REPLICATION_REMOVE_ACTION).await?;
        let req: admin_types::SRRemoveReq = json_body(&mut c).await?;
        let status = self.app.repl.site_replication_sys.remove_peer_cluster(&self.app.repl, &object_api, req).await.map_err(|err| failed(&c, &err))?;
        c.ok_json(&status)
    }

    // SiteReplicationInfo - GET /api/v1/site-replication
    pub async fn site_replication_info(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::SITE_REPLICATION_INFO_ACTION).await?;
        let info = self.app.repl.site_replication_sys.get_cluster_info().await.map_err(|err| c.fail_err(&err))?;
        c.ok_json(&info)
    }

    // SiteReplicationStatus - GET /api/v1/site-replication/status
    pub async fn site_replication_status(&self, c: AdminCall) -> AdminResult {
        let (object_api, _) = c.auth(policy::SITE_REPLICATION_INFO_ACTION).await?;
        let opts = sr_status_options(|key| c.form(key));
        let mut info = self.app.repl.site_replication_sys.site_replication_status(&self.app.repl, &object_api, opts).await.map_err(|err| c.fail_err(&err))?;
        // Report the ILMExpiryStats only if at least one site has replication of ILM expiry enabled
        if !info.sites.values().any(|site| site.replicate_ilm_expiry) {
            // explicitly send nil for ILMExpiryStats
            info.ilm_expiry_stats = admin_types::gomap::GoMap::nil();
        }
        c.ok_json(&info)
    }

    // SiteReplicationEdit - PUT /api/v1/site-replication/edit
    pub async fn site_replication_edit(&self, mut c: AdminCall) -> AdminResult {
        c.auth(policy::SITE_REPLICATION_ADD_ACTION).await?;
        let site: admin_types::PeerInfo = json_body(&mut c).await?;
        let opts = admin_types::SREditOptions { disable_ilm_expiry_replication: c.form("disableILMExpiryReplication") == "true", enable_ilm_expiry_replication: c.form("enableILMExpiryReplication") == "true" };
        let status = self.app.repl.site_replication_sys.edit_peer_cluster(&self.app.repl, site, opts).await.map_err(|err| failed(&c, &err))?;
        c.ok_json(&status)
    }

    // SiteReplicationResyncOp - POST /api/v1/site-replication/resync/{operation}
    pub(crate) async fn site_replication_resync_op(&self, mut c: AdminCall) -> AdminResult {
        let (object_api, _) = c.auth(policy::SITE_REPLICATION_RESYNC_ACTION).await?;
        let peer: admin_types::PeerInfo = json_body(&mut c).await?;
        let sys = &self.app.repl.site_replication_sys;
        let op = admin_types::SiteResyncOp::from(c.var("operation"));
        let status = if op == admin_types::SITE_RESYNC_START {
            sys.start_resync(&self.app.repl, &object_api, peer).await
        } else if op == admin_types::SITE_RESYNC_CANCEL {
            sys.cancel_resync(&self.app.repl, &object_api, peer).await
        } else {
            Err(err_sr_invalid_request(anyhow::Error::new(RequestError::InvalidArgument)))
        };
        c.ok_json(&status.map_err(|err| c.fail_err(&err))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> String {
        move |key| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string()).unwrap_or_default()
    }

    #[test]
    fn a_status_call_without_options_asks_for_the_whole_replicated_state() {
        let opts = sr_status_options(query(&[]));
        assert!(opts.buckets && opts.users && opts.policies && opts.groups && opts.ilm_expiry_rules);
        assert!(!opts.peer_state && !opts.metrics && !opts.show_deleted);
    }

    #[test]
    fn a_status_call_gets_what_it_asks_for_and_no_more() {
        let opts = sr_status_options(query(&[("users", "true"), ("peer-state", "true"), ("entity", "user"), ("entityvalue", "alice")]));
        assert!(opts.users && opts.peer_state);
        assert!(!opts.buckets && !opts.policies && !opts.groups && !opts.ilm_expiry_rules);
        assert_eq!((opts.entity.as_str(), opts.entity_value.as_str()), ("user", "alice"));
    }

    #[test]
    fn only_the_word_true_switches_an_option_on() {
        let opts = sr_status_options(query(&[("buckets", "1"), ("users", "TRUE"), ("groups", "true")]));
        assert!(opts.groups && !opts.buckets && !opts.users);
    }
}
