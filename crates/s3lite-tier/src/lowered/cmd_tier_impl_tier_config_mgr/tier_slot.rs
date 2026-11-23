use std::sync::Arc;
use crate::cmd::{
    TierConfigMgr,
    TierManagerHandle,
};

/// The tier manager behind the slot of the process state (the composition root and the test beds read the concrete manager through it).
pub trait TierSlot {
    /// The manager the composition code installed (panics like an empty slot when none is installed or another type is).
    fn concrete_manager(&self) -> Arc<TierConfigMgr>;
}

impl TierSlot for s3lite_state::Svc<dyn TierManagerHandle> {
    fn concrete_manager(&self) -> Arc<TierConfigMgr> {
        let handle = self.svc_arc().unwrap_or_else(|error| std::panic::panic_any(error));
        handle.hub_into_any_arc().downcast::<TierConfigMgr>().unwrap_or_else(|_| panic!("the tier slot holds another type than TierConfigMgr"))
    }
}
