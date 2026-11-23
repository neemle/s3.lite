use crate::{ObjectInfo, ObjectOptions};
use crate::batch_rotate::new_encryption::NewEncryption;

/// An object on its way to the copy that holds the new key: the object as it will be written, how, and the pool of the
/// copy that was read (-1 with a single pool).
pub struct RewritePlan {
    pub object: ObjectInfo,
    pub destination: ObjectOptions,
    pub pool: i64,
    pub encryption: NewEncryption,
}
