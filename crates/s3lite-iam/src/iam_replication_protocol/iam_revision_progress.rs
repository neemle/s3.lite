use crate::prelude::*;
use crate::iam_replication_protocol::iam_revision_status::IamRevisionStatus;

#[derive(Debug, Clone, Default)]
pub struct IamRevisionProgress {
    pub instances: HashMap<String, String>,
    pub acknowledged: HashMap<String, String>,
}

impl IamRevisionProgress {
    // A site endpoint can balance requests across nodes sharing durable IAM state.
    // Switching between known node incarnations preserves ACKs; a new incarnation
    // conservatively invalidates them so restoring an old backend cannot inherit
    // acknowledgements from before the restore.
    pub fn observe_peer(&mut self, status: &IamRevisionStatus) {
        // if p.Instances == nil { make } -- always initialized in Rust
        if self.instances.get(&status.node) != Some(&status.instance) {
            self.instances.insert(status.node.clone(), status.instance.clone());
            self.acknowledged = HashMap::new();
        }
        // NOTE: the reference also resets when p.Acknowledged == nil; an empty map and nil are
        // indistinguishable here
    }
}
