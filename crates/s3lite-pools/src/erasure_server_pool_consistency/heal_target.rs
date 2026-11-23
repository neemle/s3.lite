use crate::*;

// HealTarget addresses the object version that a heal run is about.
#[derive(Clone, Copy)]
pub struct HealTarget<'a> {
    pub object: ObjectRef<'a>,
    pub version_id: &'a str,
}
