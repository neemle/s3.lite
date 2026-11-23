use crate::admin_types;

#[derive(Clone, Debug, Default)]
pub struct SrGroupDesc {
    pub group_desc: admin_types::GroupDesc,
    pub deployment_id: String,
}

impl std::ops::Deref for SrGroupDesc {
    type Target = admin_types::GroupDesc;
    fn deref(&self) -> &Self::Target {
        &self.group_desc
    }
}
