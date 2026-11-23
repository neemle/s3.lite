use crate::*;

// DeleteBatch is the set of objects of one bucket that a reconciled delete removes.
#[derive(Clone, Copy)]
pub struct DeleteBatch<'a> {
    pub bucket: &'a str,
    pub objects: &'a [ObjectToDelete],
    // The Object Lock state each checked ILM expiry was approved with, see ExpirationOptions.ApprovedProtection.
    pub approved: &'a [ObjectLockState],
}
