use crate::*;
use crate::prelude::*;
use std::collections::HashMap;
use s3lite_ctx::Ctx;

// unreadTagMappings reuses the normal user/group mapping lookup without lazy
// storage reads. Missing cache entries contribute no candidates; the regular
// authorization still decides whether any candidate is allowed.
pub struct UnreadTagMappings {
    pub iam_store_sys: Arc<IAMStoreSys>,
}

impl std::ops::Deref for UnreadTagMappings {
    type Target = IAMStoreSys;
    fn deref(&self) -> &IAMStoreSys {
        &self.iam_store_sys
    }
}

#[async_trait::async_trait]
impl IamMappingLoader for UnreadTagMappings {
    fn get_users_sys_type(&self) -> UsersSysType {
        self.iam_store_sys.iam_storage_api.get_users_sys_type()
    }

    async fn load_mapped_policy(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _mapping: &MappedPolicyMap) -> Result<()> {
        Err(IamError::NoSuchPolicy.into())
    }

    async fn load_group(&self, _ctx: &Ctx, _name: &str, _m: &mut HashMap<String, GroupInfo>) -> Result<()> {
        Err(IamError::NoSuchGroup.into())
    }
}
