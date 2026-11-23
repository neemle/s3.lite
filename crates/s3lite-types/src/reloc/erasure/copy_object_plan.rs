
// copyObjectPlan fixes placement before a caller prepares encrypted or compressed
// bytes. A reference can only be made in the pool holding the source version.
#[derive(Clone, Debug, Default)]
pub struct CopyObjectPlan {
    pub pool_idx: i32,
    pub rewrite: bool,
}
