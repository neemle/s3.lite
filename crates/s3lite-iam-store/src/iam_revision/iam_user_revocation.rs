use crate::*;

// A revocation advances the boundary even when a newer identity already
// exists. Keep this operation distinct from replacing/deleting that identity.
#[derive(Default, Clone)]
pub struct IamUserRevocation {
    pub user_identity: UserIdentity, // embedded
    pub retained: bool,
}
