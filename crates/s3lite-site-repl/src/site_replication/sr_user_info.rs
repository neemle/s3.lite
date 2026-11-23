use crate::admin_types;

#[derive(Clone, Debug, Default)]
pub struct SrUserInfo {
    pub user_info: admin_types::UserInfo,
    pub deployment_id: String,
}

impl std::ops::Deref for SrUserInfo {
    type Target = admin_types::UserInfo;
    fn deref(&self) -> &Self::Target {
        &self.user_info
    }
}
