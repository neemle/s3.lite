use crate::prelude::*;
use s3lite_types::reloc::iam::UserIdentity;
use s3lite_ports::cmd::iam_cache::IamCache;

/// The identity table a cleanup pass works on: regular users and service accounts, or STS accounts.
#[derive(Clone, Copy)]
pub(super) enum IdentityTable {
    UsersAndServiceAccounts,
    StsAccounts,
}

impl IdentityTable {
    pub(super) fn of(self, cache: &mut IamCache) -> &mut HashMap<String, UserIdentity> {
        match self {
            Self::UsersAndServiceAccounts => &mut cache.iam_users_map,
            Self::StsAccounts => &mut cache.iam_sts_accounts_map,
        }
    }
}
