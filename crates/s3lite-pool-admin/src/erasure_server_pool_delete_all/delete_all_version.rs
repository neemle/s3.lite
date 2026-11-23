use crate::erasure_server_pool_delete_all::delete_all_copy::DeleteAllCopy;

// deleteAllVersion is a version of the key, "null" for the null version, and
// its copies in all pools, the newest write first and, on equal times, the
// lower pool first. The first copy is the one reads choose.
#[derive(Clone)]
pub struct DeleteAllVersion {
    pub id: String,
    pub copies: Vec<DeleteAllCopy>,
}
