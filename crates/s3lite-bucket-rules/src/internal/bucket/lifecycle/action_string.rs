#![warn(unused_must_use)]
use crate::internal::bucket::lifecycle::lifecycle::{
    ACTION_COUNT, Action, DELETE_ACTION, DELETE_ALL_VERSIONS_ACTION, DELETE_RESTORED_ACTION,
    DELETE_RESTORED_VERSION_ACTION, DELETE_VERSION_ACTION, DEL_MARKER_DELETE_ALL_VERSIONS_ACTION,
    NONE_ACTION, TRANSITION_ACTION, TRANSITION_VERSION_ACTION,
};

// An "invalid array index" compiler error signifies that the constant values have changed.
// Re-run the stringer command to generate them again.
const _: () = {
    assert!(NONE_ACTION.0 == 0);
    assert!(DELETE_ACTION.0 == 1);
    assert!(DELETE_VERSION_ACTION.0 == 2);
    assert!(TRANSITION_ACTION.0 == 3);
    assert!(TRANSITION_VERSION_ACTION.0 == 4);
    assert!(DELETE_RESTORED_ACTION.0 == 5);
    assert!(DELETE_RESTORED_VERSION_ACTION.0 == 6);
    assert!(DELETE_ALL_VERSIONS_ACTION.0 == 7);
    assert!(DEL_MARKER_DELETE_ALL_VERSIONS_ACTION.0 == 8);
    assert!(ACTION_COUNT.0 == 9);
};

pub(crate) const _ACTION_NAME: &str = "NoneActionDeleteActionDeleteVersionActionTransitionActionTransitionVersionActionDeleteRestoredActionDeleteRestoredVersionActionDeleteAllVersionsActionDelMarkerDeleteAllVersionsActionActionCount";

pub(crate) const _ACTION_INDEX: [u8; 11] = [0, 10, 22, 41, 57, 80, 100, 127, 150, 182, 193];

impl Action {
    pub fn string(&self) -> String {
        let i = *self;
        let index = (i.0 - 0) as i64;
        if i.0 < 0 || index >= (_ACTION_INDEX.len() as i64) - 1 {
            return "Action(".to_string() + &(i.0 as i64).to_string() + ")";
        }
        let index = index as usize;
        _ACTION_NAME[_ACTION_INDEX[index] as usize.._ACTION_INDEX[index + 1] as usize].to_string()
    }
}

impl std::fmt::Display for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}
