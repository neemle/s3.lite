use crate::*;
use crate::prelude::*;
use s3lite_types::reloc::iam::STS_USER;
use s3lite_ctx::Ctx;
use crate::s3_client::pkg::set;
use std::collections::HashMap;
use crate::iam_sys::iam_sys::IAMSys;

// An LDAP policy mapping import in progress: the mappings whose keys normalize to the same DN are folded into one.
pub(super) struct MappingImport<'a> {
    pub(super) iam: &'a IAMSys,
    pub(super) ctx: &'a Ctx,
    pub(super) is_group: bool,
    pub(super) stored_keys: set::StringSet,
    pub(super) policy_map: &'a mut HashMap<String, MappedPolicy>,
}

impl MappingImport<'_> {
    // Replaces the original keys of one DN by its normalized key.
    pub(super) async fn normalize_key(&mut self, normalized_key: &str, original_keys: &[String]) -> Result<()> {
        if original_keys.len() > 1 {
            self.drop_duplicates(normalized_key, original_keys).await?;
        }

        // Replacing origKeys[0] with normKey in the policyMap

        // len(origKeys) is always > 0, so here len(origKeys) == 1
        let mapping_value = self.policy_map.remove(&original_keys[0]).unwrap_or_default();
        self.policy_map.insert(normalized_key.to_string(), mapping_value);
        iam_log_event(self.ctx, "import-ldap-normalize: normalized LDAP DN mapping from `%s` to `%s`", &[&original_keys[0], &normalized_key]);

        self.delete_stored_mapping(&original_keys[0]).await;
        Ok(())
    }

    // If there are multiple DN keys that normalize to the same value, the policy mappings must be equal (else it is an
    // error); the extra ones are removed from the map and from storage.
    async fn drop_duplicates(&mut self, normalized_key: &str, original_keys: &[String]) -> Result<()> {
        let first_mapped_policies = self.policy_map[&original_keys[0]].policy_set();
        let policies_differ = original_keys[1..].iter().any(|key| !first_mapped_policies.equals(&self.policy_map[key].policy_set()));
        if policies_differ {
            return Err(anyhow!("multiple DNs map to the same LDAP DN[{normalized_key}]: {original_keys:?}; please remove DNs that are not needed"));
        }

        // Log that extra DN mappings will not be imported.
        iam_log_event(self.ctx, "import-ldap-normalize: extraneous DN mappings found for LDAP DN[%s]: %v will not be imported", &[&original_keys[0], &format!("{:?}", &original_keys[1..])]);

        // Policies mapped to the DN's are the same, so we remove the extra
        // ones from the map.
        for key in &original_keys[1..] {
            self.policy_map.remove(key);
            self.delete_stored_mapping(key).await;
        }
        Ok(())
    }

    // Remove the mapping from storage by setting the policy to "".
    async fn delete_stored_mapping(&self, key: &str) {
        if !self.stored_keys.includes(key) {
            return;
        }
        // Ignore any deletion error.
        if let Err(error) = self.iam.policy_db_set(self.ctx, MappedPolicyKey { name: key, user_type: STS_USER, is_group: self.is_group }, "").await {
            let log_error = anyhow!("failed to delete extraneous LDAP DN mapping for `{key}`: {error}");
            iam_log_if(self.ctx, Some(&log_error), &[]);
        }
    }
}
