use crate::site_replication::site_meta_info_collector::SiteMetaInfoCollector;
use crate::prelude::Result;
use s3lite_iam::IamStoreSlots;
use crate::{
    GLOBAL_CONTEXT, IAMUserType, MappedPolicyMap, REG_USER, STS_USER, SVC_USER, admin_types,
};
use crate::site_replication::err_sr::err_sr_backend_issue;


impl SiteMetaInfoCollector<'_> {
/// The policy mappings of the users by user type (regular, STS, service account) as the request wants them.
    pub(super) async fn load_user_policy_maps(&self) -> Result<[(IAMUserType, MappedPolicyMap); 3]> {
        let deps = self.site.deps();
        let store = deps.iam.store();
        let maps = [(REG_USER, MappedPolicyMap::new()), (STS_USER, MappedPolicyMap::new()), (SVC_USER, MappedPolicyMap::new())];
        if self.options.entity == admin_types::SR_USER_ENTITY {
            let (mapped_policy, found) = store.get_mapped_policy(&self.options.entity_value, false);
            if found {
                maps[0].1.insert(self.options.entity_value.clone(), mapped_policy);
            }
            return Ok(maps);
        }
        for index in [1, 0, 2] {
            store.load_mapped_policies(&GLOBAL_CONTEXT, maps[index].0, false, &maps[index].1).await.map_err(err_sr_backend_issue)?;
        }
        Ok(maps)
    }
}
