use crate::*;

// An identity create is checked against the record under the same revision
// lock as the write. Local callers may recreate a deleted access key, but may
// never replace a live stored service account that their cache did not contain.
// Replicated creates retain the normal revision ordering below and may replace
// an older live snapshot when their source revision wins.
#[derive(Default, Clone)]
pub struct IamIdentityCreate {
    pub user_identity: UserIdentity, // embedded
}
