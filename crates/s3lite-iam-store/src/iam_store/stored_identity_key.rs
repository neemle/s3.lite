use crate::*;

/// A stored identity: the access key and the kind of account it belongs to.
#[derive(Clone, Copy)]
pub struct StoredIdentityKey<'a> {
    pub access_key: &'a str,
    pub user_type: IAMUserType,
}

impl<'a> StoredIdentityKey<'a> {
    pub fn new(access_key: &'a str, user_type: IAMUserType) -> Self {
        Self { access_key, user_type }
    }
}
