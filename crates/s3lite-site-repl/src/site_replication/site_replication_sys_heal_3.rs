use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    GLOBAL_CONTEXT, IamError, ObjectLayer, UNKNOWN_IAM_USER_TYPE, admin_types,
    repl_log_once_if,
};
use anyhow::anyhow;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::equal_site::{is_group_desc_equal, is_policy_mapping_equal, is_user_info_equal, latest_entity, service_account_heal_item, sts_credential_heal_item};
use crate::site_replication::sr_policy_stats_summary::SrPolicyStatsSummary;
use crate::site_replication::sr_user_stats_summary::SrUserStatsSummary;
use crate::site_replication::sr_group_stats_summary::SrGroupStatsSummary;
use crate::site_replication::sr_status_info::SrStatusInfo;
use crate::site_replication::heal_route::HealRoute;
use crate::site_replication::latest_entity::LatestEntity;

impl SiteReplicationSys {
pub(super) fn peer_name_of(info: &SrStatusInfo, deployment_id: &str) -> String {
        info.sites.get(deployment_id).map_or_default(|peer| peer.name.clone())
    }

/// heal iam policies present on this site to peers, provided current cluster has the most recent update.
    pub async fn heal_policies(&self, _obj_api: &Arc<dyn ObjectLayer>, policy: &str, info: &SrStatusInfo) -> Result<()> {
        // create IAM policy on peer cluster if missing
        let empty: HashMap<String, SrPolicyStatsSummary> = HashMap::new();
        let policy_stats = info.policy_stats.get(policy).unwrap_or(&empty);
        let Some(latest) = self.latest_held_by_this_site(policy_stats, |stat| stat.policy.updated_at) else { return Ok(()) };
        let latest_peer_name = Self::peer_name_of(info, &latest.deployment_id);
        // heal policy of peers if peer does not have it.
        let missing_policy = policy_stats.iter().filter(|(deployment_id, status)| **deployment_id != self.deployment_id() && (status.policy_mismatch || !status.has_policy));
        for (deployment_id, _) in missing_policy {
            let item = admin_types::SRIAMItem {
                type_: admin_types::SRIAM_ITEM_POLICY.to_string(),
                name: policy.to_string(),
                policy: latest.stat.policy.policy.clone(),
                updated_at: latest.updated_at,
                ..Default::default()
            };
            let peer_name = Self::peer_name_of(info, deployment_id);
            self.send_iam_heal(item, &format!("Unable to heal IAM policy {policy} from peer site {latest_peer_name} -> site {peer_name}"), &format!("heal-policy-{policy}")).await;
        }
        Ok(())
    }

/// heal user policy mappings present on this site to peers, provided current cluster has the most recent update.
    pub async fn heal_user_policies(&self, _obj_api: &Arc<dyn ObjectLayer>, user: &str, info: &SrStatusInfo) -> Result<()> {
        // create user policy mapping on peer cluster if missing
        let empty: HashMap<String, SrUserStatsSummary> = HashMap::new();
        let user_stats = info.user_stats.get(user).unwrap_or(&empty);
        let Some(latest) = self.latest_held_by_this_site(user_stats, |stat| stat.user_policy.updated_at) else { return Ok(()) };
        let latest_peer_name = Self::peer_name_of(info, &latest.deployment_id);
        // heal policy of peers if peer does not have it.
        let missing_mapping = user_stats.iter().filter(|(deployment_id, status)| {
            **deployment_id != self.deployment_id() && (status.policy_mismatch || !status.has_policy_mapping) && !is_policy_mapping_equal(&status.user_policy, &latest.stat.user_policy)
        });
        for (deployment_id, _) in missing_mapping {
            let mapping = admin_types::SRPolicyMapping {
                user_or_group: user.to_string(),
                is_group: false,
                user_type: latest.stat.user_policy.user_type,
                policy: latest.stat.user_policy.policy.clone(),
                ..Default::default()
            };
            let item = admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY_MAPPING.to_string(), policy_mapping: Some(mapping), updated_at: latest.updated_at, ..Default::default() };
            let peer_name = Self::peer_name_of(info, deployment_id);
            self.send_iam_heal(item, &format!("Unable to heal IAM user policy mapping from peer site {latest_peer_name} -> site {peer_name}"), &format!("heal-user-policy-{user}")).await;
        }
        Ok(())
    }

/// heal group policy mappings present on this site to peers, provided current cluster has the most recent update.
    pub async fn heal_group_policies(&self, _obj_api: &Arc<dyn ObjectLayer>, group: &str, info: &SrStatusInfo) -> Result<()> {
        // create group policy mapping on peer cluster if missing
        let empty: HashMap<String, SrGroupStatsSummary> = HashMap::new();
        let group_stats = info.group_stats.get(group).unwrap_or(&empty);
        let Some(latest) = self.latest_held_by_this_site(group_stats, |stat| stat.group_policy.updated_at) else { return Ok(()) };
        let latest_peer_name = Self::peer_name_of(info, &latest.deployment_id);
        // heal policy of peers if peer does not have it.
        let missing_mapping = group_stats.iter().filter(|(deployment_id, status)| {
            **deployment_id != self.deployment_id() && (status.policy_mismatch || !status.has_policy_mapping) && !is_policy_mapping_equal(&status.group_policy, &latest.stat.group_policy)
        });
        for (deployment_id, _) in missing_mapping {
            let mapping = admin_types::SRPolicyMapping {
                user_or_group: group.to_string(),
                is_group: true,
                user_type: UNKNOWN_IAM_USER_TYPE as i32,
                policy: latest.stat.group_policy.policy.clone(),
                ..Default::default()
            };
            let item = admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY_MAPPING.to_string(), policy_mapping: Some(mapping), updated_at: latest.updated_at, ..Default::default() };
            let peer_name = Self::peer_name_of(info, deployment_id);
            self.send_iam_heal(item, &format!("Unable to heal IAM group policy mapping for from peer site {latest_peer_name} -> site {peer_name}"), &format!("heal-group-policy-{group}")).await;
        }
        Ok(())
    }

/// heal all users and their service accounts that are present on this site,
    /// provided current cluster has the most recent update.
    pub async fn heal_users(&self, _obj_api: &Arc<dyn ObjectLayer>, user: &str, info: &SrStatusInfo) -> Result<()> {
        // create user if missing; fix user policy mapping if missing
        let empty: HashMap<String, SrUserStatsSummary> = HashMap::new();
        let user_stats = info.user_stats.get(user).unwrap_or(&empty);
        let Some(latest) = self.latest_held_by_this_site(user_stats, |stat| stat.user_info.updated_at) else { return Ok(()) };
        let latest_peer_name = Self::peer_name_of(info, &latest.deployment_id);
        let differing = user_stats.iter().filter(|(deployment_id, status)| {
            **deployment_id != self.deployment_id() && status.user_info_mismatch && !is_user_info_equal(&latest.stat.user_info.user_info, &status.user_info.user_info)
        });
        for (deployment_id, _) in differing {
            let peer_name = Self::peer_name_of(info, deployment_id);
            let route = HealRoute { source: &latest_peer_name, target: &peer_name };
            let Some((item, kind)) = self.user_heal_item(user, &latest, &route).await else { continue };
            self.send_iam_heal(item, &format!("Unable to heal {kind} from peer site {} -> {}", route.source, route.target), &format!("heal-user-{user}")).await;
        }
        Ok(())
    }

/// The IAM item that heals the user on a peer, and what it is (for the log). `None` when there is nothing to send.
    pub(super) async fn user_heal_item(&self, user: &str, latest: &LatestEntity<SrUserStatsSummary>, route: &HealRoute<'_>) -> Option<(admin_types::SRIAMItem, &'static str)> {
        // Disabled identities are valid replication sources. CheckKey returns
        // their stored record even though authentication is denied.
        let Ok((identity, _)) = self.deps().iam_sys().check_key(&GLOBAL_CONTEXT, user).await else { return None };
        let creds = identity.credentials;
        if creds.access_key.is_empty() || creds.is_expired() {
            return None;
        }
        if creds.is_service_account() {
            return Some((service_account_heal_item(&creds, latest.updated_at), "service account"));
        }
        if creds.is_temp() && !creds.is_expired() {
            let parent_policy = self.parent_policy_of(user, &creds.parent_user, route).await?;
            return Some((sts_credential_heal_item(&creds, parent_policy, latest.updated_at), "temporary credentials"));
        }
        let user_request = admin_types::AddOrUpdateUserReq { secret_key: creds.secret_key.clone(), status: latest.stat.user_info.status.clone(), ..Default::default() };
        let user_item = admin_types::SRIAMUser { access_key: user.to_string(), is_delete_req: false, user_req: Some(user_request) };
        let item = admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_IAM_USER.to_string(), iam_user: Some(user_item), updated_at: latest.updated_at, ..Default::default() };
        Some((item, "user"))
    }

/// The policy of the parent of a temporary credential, empty when the parent is "virtual". `None` (after the log) when
    /// the parent cannot be looked up.
    pub(super) async fn parent_policy_of(&self, user: &str, parent_user: &str, route: &HealRoute<'_>) -> Option<String> {
        match self.deps().iam_sys().get_user_info(&GLOBAL_CONTEXT, parent_user).await {
            Ok(parent) => Some(parent.policy_name),
            // Parent may be "virtual" (for ldap, oidc, client tls auth, custom auth plugin), so in such cases we apply no
            // parent policy. The session token will contain info about policy to be applied.
            Err(error) if s3lite_errkit::has(&error, &IamError::NoSuchUser) => Some(String::new()),
            Err(error) => {
                repl_log_once_if(
                    &GLOBAL_CONTEXT,
                    anyhow!("Unable to heal temporary credentials from peer site {} -> {} : {error}", route.source, route.target),
                    &format!("heal-user-{user}"),
                    &[],
                );
                None
            }
        }
    }
}

impl SiteReplicationSys {
pub async fn heal_groups(&self, _obj_api: &Arc<dyn ObjectLayer>, group: &str, info: &SrStatusInfo) -> Result<()> {
        // create group if missing; fix group policy mapping if missing
        let Some(group_stats) = info.group_stats.get(group) else { return Ok(()) };
        let Some(latest) = self.latest_held_by_this_site(group_stats, |stat| stat.group_desc.updated_at) else { return Ok(()) };
        let latest_peer_name = info.sites.get(&latest.deployment_id).map_or_default(|peer| peer.name.clone());
        let unhealthy_peers = group_stats
            .iter()
            .filter(|(deployment_id, status)| **deployment_id != self.deployment_id() && status.group_desc_mismatch && !is_group_desc_equal(&latest.stat.group_desc.group_desc, &status.group_desc.group_desc));
        for (deployment_id, _) in unhealthy_peers {
            let peer_name = info.sites.get(deployment_id).map_or_default(|peer| peer.name.clone());
            let update_req = admin_types::GroupAddRemove {
                group: group.to_string(),
                status: latest.stat.group_desc.status.clone().into(),
                members: latest.stat.group_desc.members.clone(),
                is_remove: false,
            };
            let item = admin_types::SRIAMItem {
                type_: admin_types::SRIAM_ITEM_GROUP_INFO.to_string(),
                group_info: Some(admin_types::SRGroupInfo { update_req }),
                updated_at: latest.updated_at,
                ..Default::default()
            };
            self.send_iam_heal(item, &format!("Unable to heal group from peer site {latest_peer_name} -> site {peer_name}"), &format!("heal-group-{group}")).await;
        }
        Ok(())
    }

/// The latest state of an entity when this site holds it: healing goes from the site with the latest state. `None` when
    /// site replication is not enabled or another site holds the latest state.
    pub fn latest_held_by_this_site<Stat: Clone + Default>(&self, stats: &std::collections::HashMap<String, Stat>, updated_at_of: impl Fn(&Stat) -> Timestamp) -> Option<LatestEntity<Stat>> {
        if !self.is_enabled() {
            return None;
        }
        let latest = latest_entity(stats, updated_at_of);
        // heal only from the site with latest info.
        (latest.deployment_id == self.deployment_id()).then_some(latest)
    }

/// Sends an IAM item to the peers; a failure is logged once as `<failure_prefix> : <error>`.
    pub async fn send_iam_heal(&self, item: admin_types::SRIAMItem, failure_prefix: &str, log_id: &str) {
        if let Err(error) = self.iam_change_hook(item).await {
            repl_log_once_if(&GLOBAL_CONTEXT, anyhow!("{failure_prefix} : {error}"), log_id, &[]);
        }
    }
}
