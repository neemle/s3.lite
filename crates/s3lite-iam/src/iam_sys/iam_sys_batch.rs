use crate::*;
use crate::prelude::*;
use crate::internal::arn;
use crate::pkg::policy;
use crate::iam_sys::iam_sys::IAMSys;

impl IAMSys {
    // The names of the policies that are mapped to the principal.
    pub(super) async fn batch_mapped_policy_names(&self, principal: &BatchJobPrincipal, args: &policy::Args, snapshot: &BatchPolicySnapshot) -> Result<Vec<String>> {
        let derived = principal.temp || principal.service;
        let owner_derived = derived && principal.parent_user == self.auth.active_cred().read().access_key;
        if principal.typ == BATCH_SUBMITTER_ROOT || owner_derived {
            return Ok(Vec::new());
        }
        if !derived {
            let own = snapshot.mapped_policies(&principal.access_key, &args.groups).await?;
            return Ok(own.into_iter().collect());
        }
        let role_arn = args.get_role_arn();
        if !role_arn.is_empty() {
            let parsed = arn::parse_text(&role_arn)?;
            return Ok(new_mapped_policy(&self.roles_map.read().get(&parsed).cloned().unwrap_or_default()).to_slice());
        }
        let mut names: Vec<String> = snapshot.mapped_policies(&principal.parent_user, &args.groups).await?.iter().cloned().collect();
        // The claimed policies apply only when nothing is mapped.
        if names.is_empty() {
            let (claimed, found) = policy::get_policies_from_claims(&args.claims, &self.iam_policy_claim_name_open_id());
            if found {
                names.extend(claimed.to_slice());
            }
        }
        Ok(names)
    }

    // batchLocalPolicies returns every local policy that can take part in the
    // decision on args: mapped, the mapped policies merged as IsAllowed would
    // merge them, when withMapped is set (no authorization plugin), and session,
    // the session policy. Each is nil when it takes no part.
    pub async fn batch_local_policies(&self, principal: &BatchJobPrincipal, args: &policy::Args, with_mapped: bool, snapshot: Option<&BatchPolicySnapshot>) -> Result<(Option<policy::Policy>, Option<policy::Policy>)> {
        if with_mapped && args.is_owner {
            // IsAllowed does not evaluate any policy for the owner.
            return Ok((None, None));
        }
        let mut mapped: Option<policy::Policy> = None;
        if with_mapped {
            // The caller holds the snapshot through evaluation. LazyLock mapping loads and
            // selected documents therefore belong to one cache revision.
            let snapshot = snapshot.unwrap();
            let names = self.batch_mapped_policy_names(principal, args, snapshot).await?;
            mapped = Some(policy::merge_all_policies(&batch_policies_named(snapshot, &names).await?));
        }
        let inherits_parent_policy = principal.service && principal.claims.get(&iam_policy_claim_name_sa()).and_then(|claim| claim.as_str()) == Some(INHERITED_POLICY_TYPE);
        if (principal.temp || principal.service) && !inherits_parent_policy {
            return Ok((mapped, batch_session_policy(principal)?));
        }
        Ok((mapped, None))
    }
}
