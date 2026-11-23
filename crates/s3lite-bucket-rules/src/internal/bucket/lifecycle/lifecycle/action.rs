use serde::{Deserialize, Serialize};
use crate::internal::bucket::lifecycle::lifecycle::constants::{DELETE_ACTION, DELETE_ALL_VERSIONS_ACTION, DELETE_RESTORED_ACTION, DELETE_RESTORED_VERSION_ACTION, DELETE_VERSION_ACTION, DEL_MARKER_DELETE_ALL_VERSIONS_ACTION};

/// Action represents a delete action or other transition
/// actions that will be implemented later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct Action(pub i32);

impl Action {
/// DeleteRestored - Returns true if action demands delete on restored objects
    pub fn delete_restored(&self) -> bool {
        *self == DELETE_RESTORED_ACTION || *self == DELETE_RESTORED_VERSION_ACTION
    }

/// DeleteVersioned - Returns true if action demands delete on a versioned object
    pub fn delete_versioned(&self) -> bool {
        *self == DELETE_VERSION_ACTION || *self == DELETE_RESTORED_VERSION_ACTION
    }

/// DeleteAll - Returns true if the action demands deleting all versions of an object
    pub fn delete_all(&self) -> bool {
        *self == DELETE_ALL_VERSIONS_ACTION || *self == DEL_MARKER_DELETE_ALL_VERSIONS_ACTION
    }

/// Delete - Returns true if action demands delete on all objects (including restored)
    pub fn delete(&self) -> bool {
        if self.delete_restored() {
            return true;
        }
        *self == DELETE_VERSION_ACTION || *self == DELETE_ACTION || *self == DELETE_ALL_VERSIONS_ACTION || *self == DEL_MARKER_DELETE_ALL_VERSIONS_ACTION
    }
}
