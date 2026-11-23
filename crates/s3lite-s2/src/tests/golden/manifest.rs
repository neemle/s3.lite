use serde::Deserialize;
use crate::tests::golden::case::Case;

#[derive(Deserialize)]
pub(super) struct Manifest {
    pub(super) cases: Vec<Case>,
}
