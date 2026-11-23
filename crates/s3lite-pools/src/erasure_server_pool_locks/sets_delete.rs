use crate::*;

// SetsDelete is a bulk delete of a single pool whose sets do not share one lock table.
pub struct SetsDelete<'a> {
    pub bucket: &'a str,
    pub objects: &'a [ObjectToDelete],
    pub options: ObjectOptions,
    pub timeout: &'a DynamicTimeout,
}
