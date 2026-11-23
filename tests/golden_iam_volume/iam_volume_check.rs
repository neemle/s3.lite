use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_time::Timestamp;
use crate::golden_common::{TempDir, gunzip, read, untar};
use serde_json::Value;
use s3lite_ctx::Ctx;
use std::path::{Path, PathBuf};
use crate::read_format::{iam_file, same_json};
use crate::vol::Vol;
use crate::kms_ref::KmsRef;

/// An IAM volume under test: its name, the unpacked volume and the KMS (when the volume is encrypted).
pub(super) struct IamVolumeCheck<'a> {
    pub(super) name: &'a str,
    pub(super) vol: &'a Vol,
    pub(super) kms: KmsRef<'a>,
}

impl IamVolumeCheck<'_> {
fn file(&self, rel: &str) -> Vec<u8> {
        iam_file(self.vol, rel, self.kms)
    }

pub(super) fn check_format(&self) {
        let raw = self.file("config/iam/format.json");
        let f: IamFormat = serde_json::from_slice(&raw).unwrap();
        assert_eq!(f.version, 1);
    }

pub(super) fn check_users(&self) {
        let name = self.name;
        for (user, rec) in self.vol.manifest["users"].as_object().unwrap() {
            let raw = self.file(&format!("config/iam/users/{user}/identity.json"));
            let mut user_identity = UserIdentity::default();
            unmarshal_iam_any(&raw, &mut user_identity).unwrap_or_else(|error| panic!("{name} {user}: {error}"));
            assert_eq!(user_identity.credentials.access_key, *user);
            assert_eq!(user_identity.credentials.secret_key, rec["secret"].as_str().unwrap());
            let want_status = if rec["status"] == "enabled" { "on" } else { "off" };
            assert_eq!(user_identity.credentials.status, want_status, "{user}");
            assert_eq!(user_identity.version, 1);
            let again = marshal_iam_any(&user_identity).unwrap();
            same_json(&format!("{user} identity.json re-encode"), &raw, &again);
        }
    }

pub(super) fn check_service_accounts(&self) {
        let name = self.name;
        for sa in self.vol.manifest["serviceAccounts"].as_array().unwrap() {
            let ak = sa["access"].as_str().unwrap();
            let raw = self.file(&format!("config/iam/service-accounts/{ak}/identity.json"));
            let mut user_identity = UserIdentity::default();
            unmarshal_iam_any(&raw, &mut user_identity).unwrap_or_else(|error| panic!("{name} svc {ak}: {error}"));
            assert_eq!(user_identity.credentials.access_key, ak);
            assert_eq!(user_identity.credentials.secret_key, sa["secret"].as_str().unwrap());
            assert_eq!(user_identity.credentials.parent_user, sa["parent"].as_str().unwrap());
            assert!(user_identity.credentials.is_service_account(), "{ak} must be a service account (sa-policy claim)");
            if sa["inlinePolicy"] == true {
                assert!(!user_identity.credentials.is_implied_policy());
            }
            let again = marshal_iam_any(&user_identity).unwrap();
            same_json(&format!("{ak} svc identity.json re-encode"), &raw, &again);
        }
    }

pub(super) fn check_sts(&self) {
        let name = self.name;
        for sts_entry in self.vol.manifest["sts"].as_array().unwrap() {
            let ak = sts_entry["access"].as_str().unwrap();
            let raw = self.file(&format!("config/iam/sts/{ak}/identity.json"));
            let mut user_identity = UserIdentity::default();
            unmarshal_iam_any(&raw, &mut user_identity).unwrap_or_else(|error| panic!("{name} sts {ak}: {error}"));
            assert_eq!(user_identity.credentials.access_key, ak);
            assert_eq!(user_identity.credentials.session_token, sts_entry["token"].as_str().unwrap());
            assert_eq!(user_identity.credentials.parent_user, "alice");
            assert!(user_identity.credentials.is_temp());
            let again = marshal_iam_any(&user_identity).unwrap();
            same_json(&format!("{ak} sts identity.json re-encode"), &raw, &again);
        }
    }

pub(super) fn check_groups(&self) {
        let name = self.name;
        for (group_name, members) in self.vol.manifest["groups"].as_object().unwrap() {
            let raw = self.file(&format!("config/iam/groups/{group_name}/members.json"));
            let mut gi = GroupInfo::default();
            unmarshal_iam_any(&raw, &mut gi).unwrap_or_else(|error| panic!("{name} group {group_name}: {error}"));
            let want: Vec<String> = members.as_array().unwrap().iter().map(|member| member.as_str().unwrap().to_string()).collect();
            let mut got = gi.members.clone();
            got.sort();
            let mut w = want;
            w.sort();
            assert_eq!(got, w, "{group_name} members");
            let again = marshal_iam_any(&gi).unwrap();
            same_json(&format!("{group_name} members.json re-encode"), &raw, &again);
        }
    }

/// canned policies
    pub(super) fn check_policies(&self) {
        let name = self.name;
        for (policy_name, body) in self.vol.manifest["policies"].as_object().unwrap() {
            let raw = self.file(&format!("config/iam/policies/{policy_name}/policy.json"));
            let mut doc = PolicyDoc::default();
            unmarshal_iam_any(&raw, &mut doc).unwrap_or_else(|error| panic!("{name} policy {policy_name}: {error}"));
            assert_eq!(doc.version, 1);
            assert!(!doc.policy.statements.is_empty());
            assert!(!doc.create_date.is_zero());
            let again = marshal_iam_any(&doc).unwrap();
            same_json(&format!("{policy_name} policy.json re-encode"), &raw, &again);
            // what the admin API stored must round trip through the policy parser as well
            let parsed = s3lite_api::pkg::policy::parse_config(std::io::Cursor::new(body.as_str().unwrap().as_bytes().to_vec()));
            assert!(parsed.is_ok(), "{}: {:?}", policy_name, parsed.err());
        }
    }

/// policy mappings
    pub(super) fn check_user_policy_mappings(&self) {
        let name = self.name;
        for (user, rec) in self.vol.manifest["users"].as_object().unwrap() {
            let pols = rec["policies"].as_array().unwrap();
            if pols.is_empty() {
                continue;
            }
            let raw = self.file(&format!("config/iam/policydb/users/{user}.json"));
            let mut mp = MappedPolicy::default();
            unmarshal_iam_any(&raw, &mut mp).unwrap_or_else(|error| panic!("{name} mapping {user}: {error}"));
            let want: Vec<&str> = pols.iter().map(|policy_name| policy_name.as_str().unwrap()).collect();
            assert_eq!(mp.policies, want.join(","));
            let again = marshal_iam_any(&mp).unwrap();
            same_json(&format!("{user} policydb re-encode"), &raw, &again);
        }
    }

pub(super) fn check_group_policy_mapping(&self) {
        let raw = self.file("config/iam/policydb/groups/devs.json");
        let mut mp = MappedPolicy::default();
        unmarshal_iam_any(&raw, &mut mp).unwrap();
        assert_eq!(mp.policies, "writedata1");
        let again = marshal_iam_any(&mp).unwrap();
        same_json("group policydb re-encode", &raw, &again);
    }
}
