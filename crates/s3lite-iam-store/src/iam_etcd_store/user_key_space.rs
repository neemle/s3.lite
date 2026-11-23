use crate::*;

// The etcd keys the users of one type live below.
#[derive(Clone, Copy)]
pub(super) struct UserKeySpace<'a> {
    pub(super) user_type: IAMUserType,
    pub(super) base_prefix: &'a str,
}
