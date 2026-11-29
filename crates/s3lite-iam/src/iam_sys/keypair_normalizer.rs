use crate::prelude::*;
use crate::internal::config::identity::ldap::Config as LdapConfig;
use crate::iam_sys::iam_sys_get_normalize::LdapImportPort;
use crate::pkg::ldap;
use crate::admin_types;
use std::collections::HashMap;

// Validates and normalizes the parent and the groups of the access key pairs of LDAP users against the directory.
pub(super) struct KeypairNormalizer<'a, Connection> {
    pub(super) port: &'a LdapImportPort<Connection>,
    pub(super) ldap_config: &'a LdapConfig,
    pub(super) connection: Connection,
    pub(super) collected_errors: Vec<Error>,
    pub(super) skipped_access_keys: Vec<String>,
    pub(super) updated_requests: HashMap<String, admin_types::SRSvcAccCreate>,
}

impl<Connection> KeypairNormalizer<'_, Connection> {
    pub(super) fn normalize(&mut self, access_key: &str, create_request: &admin_types::SRSvcAccCreate) {
        let parent = &create_request.parent;
        if ldap::normalize_dn(parent).is_err() {
            // not a valid DN, ignore.
            return;
        }

        // For the parent value, we require that the parent exists in the LDAP
        // server and is under a configured base DN.
        let lookup = self.port.lookup_user(self.ldap_config, &mut self.connection, parent);
        let (validated_parent, is_under_base_dn) = match lookup {
            Ok(validated) => validated,
            Err(error) => {
                self.collected_errors.push(anyhow!("could not validate parent exists in LDAP directory: {error}"));
                return;
            }
        };
        let validated_parent = match validated_parent {
            Some(validated) if is_under_base_dn => validated,
            _ => {
                self.skipped_access_keys.push(access_key.to_string());
                return;
            }
        };

        let (normalized_groups, groups_changed) = self.normalize_groups(&create_request.groups);
        if validated_parent.norm_dn != *parent || groups_changed {
            let mut updated_request = create_request.clone();
            updated_request.parent = validated_parent.norm_dn;
            updated_request.groups = normalized_groups;

            self.updated_requests.insert(access_key.to_string(), updated_request);
        }
    }

    // The normalized DNs of the groups found in the directory, and whether any differs from what was given.
    fn normalize_groups(&mut self, groups: &[String]) -> (Vec<String>, bool) {
        let mut normalized_groups: Vec<String> = Vec::new();
        let mut has_diff = false;
        for group in groups.iter() {
            // For a group, we store the normalized DN even if it not under a
            // configured base DN.
            let validated_group = match self.port.lookup_group(self.ldap_config, &mut self.connection, group) {
                Ok((validated_group, _)) => validated_group,
                Err(error) => {
                    self.collected_errors.push(anyhow!("could not validate group exists in LDAP directory: {error}"));
                    continue;
                }
            };
            let Some(validated_group) = validated_group else {
                // DN group was not found in the LDAP directory for access-key
                continue;
            };

            has_diff |= &validated_group.norm_dn != group;
            normalized_groups.push(validated_group.norm_dn);
        }
        (normalized_groups, has_diff)
    }
}
