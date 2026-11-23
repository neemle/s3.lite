use crate::*;

/// Where an IAM record is persisted and how (Go's `path` and `opts ...options` arguments of `saveIAMRevision`).
pub struct IamRevisionTarget<'a> {
    pub path: &'a str,
    pub opts: Vec<Options>,
}
