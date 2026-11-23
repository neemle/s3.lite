use crate::*;
use crate::iam_replication_protocol::constants::IAM_REVISION_INSTANCE;
use crate::iam_replication_protocol::iam_revision_status::IamRevisionStatus;

/// Methods of `IAMStoreSys` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait IAMStoreSysIamReplicationProtocol1 {
    fn iam_revision_status(&self) -> IamRevisionStatus;
}

impl IAMStoreSysIamReplicationProtocol1 for IAMStoreSys {
    fn iam_revision_status(&self) -> IamRevisionStatus {
        let mut node = self.auth.local_node_name();
        if node.is_empty() {
            node = "local".to_string();
        }
        IamRevisionStatus { version: IAM_REVISION_PROTOCOL, node, instance: IAM_REVISION_INSTANCE.clone(), digest: self.revision_index().digest() }
    }
}
