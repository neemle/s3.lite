use crate::*;
use crate::prelude::*;
use crate::iam_sys::iam_sys::IAMSys;
use crate::iam_sys::service_account::iam_system;

/// The identity store behind the IAM slot of the process state (the crate's own code, the admin and STS handlers).
pub trait IamStoreSlots {
    /// The store once the IAM system is initialized (panics before).
    fn store(&self) -> Arc<IAMStoreSys>;
    /// The store when the IAM system has one yet.
    fn try_store(&self) -> Option<Arc<IAMStoreSys>>;
}

impl IamStoreSlots for IamState {
    fn store(&self) -> Arc<IAMStoreSys> {
        IAMSys::store(&iam_system(self))
    }
    fn try_store(&self) -> Option<Arc<IAMStoreSys>> {
        iam_system(self).store.read().clone()
    }
}
