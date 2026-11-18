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
    serde_json::from_slice(&body).map_err(|err| c.fail_err(&errSRInvalidRequest(err)))
}

/// The error reply of a failed operation, which is logged as well.
fn failed(c: &AdminCall, err: &Error) -> AdminErr {
    adminLogIf(&c.ctx, err, &[]);
    c.fail_err(err)
}

/// The options of a status call: what the query asks for, everything of the replicated state when it asks for nothing.
pub(crate) fn srStatusOptions(form: impl Fn(&str) -> String) -> admin_types::SRStatusOptions {
    let flag = |key: &str| form(key) == "true";
    let opts = admin_types::SRStatusOptions {
        Buckets: flag("buckets"),
        Policies: flag("policies"),
        Groups: flag("groups"),
        Users: flag("users"),
        ILMExpiryRules: flag("ilm-expiry-rules"),
        PeerState: flag("peer-state"),
        Entity: admin_types::GetSREntityType(&form("entity")),
        EntityValue: form("entityvalue"),
        ShowDeleted: flag("showDeleted"),
        Metrics: flag("metrics"),
    };
    // default options to all if status options are unset for backward compatibility
    if opts == admin_types::SRStatusOptions::default() {
        return admin_types::SRStatusOptions { Buckets: true, Users: true, Policies: true, Groups: true, ILMExpiryRules: true, ..opts };
    }
    opts
}

impl adminAPIHandlers {
    // SiteReplicationAdd - PUT /api/v1/site-replication
    pub async fn SiteReplicationAdd(&self, mut c: AdminCall) -> AdminResult {
        c.auth(policy::SiteReplicationAddAction).await?;
        let sites: Vec<admin_types::PeerSite> = json_body(&mut c).await?;
        let opts = admin_types::SRAddOptions { ReplicateILMExpiry: c.form("replicateILMExpiry") == "true" };
        let status = self.app.repl.site_replication_sys.AddPeerClusters(&self.app.repl, sites, opts).await.map_err(|err| failed(&c, &err))?;
        c.ok_json(&status)
    }

    // SiteReplicationRemove - DELETE /api/v1/site-replication
    pub async fn SiteReplicationRemove(&self, mut c: AdminCall) -> AdminResult {
        let (objectAPI, _) = c.auth(policy::SiteReplicationRemoveAction).await?;
        let req: admin_types::SRRemoveReq = json_body(&mut c).await?;
        let status = self.app.repl.site_replication_sys.RemovePeerCluster(&self.app.repl, &objectAPI, req).await.map_err(|err| failed(&c, &err))?;
        c.ok_json(&status)
    }

    // SiteReplicationInfo - GET /api/v1/site-replication
    pub async fn SiteReplicationInfo(&self, c: AdminCall) -> AdminResult {
        c.auth(policy::SiteReplicationInfoAction).await?;
        let info = self.app.repl.site_replication_sys.GetClusterInfo().await.map_err(|err| c.fail_err(&err))?;
        c.ok_json(&info)
    }

    // SiteReplicationStatus - GET /api/v1/site-replication/status
    pub async fn SiteReplicationStatus(&self, c: AdminCall) -> AdminResult {
        let (objectAPI, _) = c.auth(policy::SiteReplicationInfoAction).await?;
        let opts = srStatusOptions(|key| c.form(key));
        let mut info = self.app.repl.site_replication_sys.SiteReplicationStatus(&self.app.repl, &objectAPI, opts).await.map_err(|err| c.fail_err(&err))?;
        // Report the ILMExpiryStats only if at least one site has replication of ILM expiry enabled
        if !info.Sites.values().any(|site| site.ReplicateILMExpiry) {
            // explicitly send nil for ILMExpiryStats
            info.ILMExpiryStats = admin_types::gomap::GoMap::nil();
        }
        c.ok_json(&info)
    }

    // SiteReplicationEdit - PUT /api/v1/site-replication/edit
    pub async fn SiteReplicationEdit(&self, mut c: AdminCall) -> AdminResult {
        c.auth(policy::SiteReplicationAddAction).await?;
        let site: admin_types::PeerInfo = json_body(&mut c).await?;
        let opts = admin_types::SREditOptions { DisableILMExpiryReplication: c.form("disableILMExpiryReplication") == "true", EnableILMExpiryReplication: c.form("enableILMExpiryReplication") == "true" };
        let status = self.app.repl.site_replication_sys.EditPeerCluster(&self.app.repl, site, opts).await.map_err(|err| failed(&c, &err))?;
        c.ok_json(&status)
    }

    // SiteReplicationResyncOp - POST /api/v1/site-replication/resync/{operation}
    pub(crate) async fn SiteReplicationResyncOp(&self, mut c: AdminCall) -> AdminResult {
        let (objectAPI, _) = c.auth(policy::SiteReplicationResyncAction).await?;
        let peer: admin_types::PeerInfo = json_body(&mut c).await?;
        let sys = &self.app.repl.site_replication_sys;
        let op = admin_types::SiteResyncOp::from(c.var("operation"));
        let status = if op == admin_types::SiteResyncStart {
            sys.startResync(&self.app.repl, &objectAPI, peer).await
        } else if op == admin_types::SiteResyncCancel {
            sys.cancelResync(&self.app.repl, &objectAPI, peer).await
        } else {
            Err(errSRInvalidRequest(anyhow::Error::new(RequestError::InvalidArgument)))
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
        let opts = srStatusOptions(query(&[]));
        assert!(opts.Buckets && opts.Users && opts.Policies && opts.Groups && opts.ILMExpiryRules);
        assert!(!opts.PeerState && !opts.Metrics && !opts.ShowDeleted);
    }

    #[test]
    fn a_status_call_gets_what_it_asks_for_and_no_more() {
        let opts = srStatusOptions(query(&[("users", "true"), ("peer-state", "true"), ("entity", "user"), ("entityvalue", "alice")]));
        assert!(opts.Users && opts.PeerState);
        assert!(!opts.Buckets && !opts.Policies && !opts.Groups && !opts.ILMExpiryRules);
        assert_eq!((opts.Entity.as_str(), opts.EntityValue.as_str()), ("user", "alice"));
    }

    #[test]
    fn only_the_word_true_switches_an_option_on() {
        let opts = srStatusOptions(query(&[("buckets", "1"), ("users", "TRUE"), ("groups", "true")]));
        assert!(opts.Groups && !opts.Buckets && !opts.Users);
    }
}
