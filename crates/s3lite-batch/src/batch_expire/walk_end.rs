use crate::prelude::Error;

/// How the walk of an expire run ended.
#[derive(Default)]
pub(super) struct WalkEnd {
    pub(super) failed: bool,
    pub(super) listing_error: Option<Error>,
}
