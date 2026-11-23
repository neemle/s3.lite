use crate::vendor::participle::engine::build::{Conv, FieldRef};

#[derive(Clone)]
pub(super) struct StdDeferred {
    pub(super) field: FieldRef,
    pub(super) conv: Conv,
    pub(super) values: Vec<String>,
}
