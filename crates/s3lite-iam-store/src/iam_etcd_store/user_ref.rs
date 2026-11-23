use crate::*;

// The identity a record belongs to: the user (or service account, or token) name and its type.
#[derive(Clone, Copy)]
pub(super) struct UserRef<'a> {
    pub(super) name: &'a str,
    pub(super) user_type: IAMUserType,
}
