use crate::*;
use crate::prelude::*;

// An edit of an identity applies to the identity as it is stored now, under
// its revision lock, not to a server's cached copy. A copy written back
// whole would undo a rotation or an edit made meanwhile through this or
// another server, whose notification this one may have missed, and bring
// back an identity deleted meanwhile. edit receives the stored record and
// changes it in place; it returns IamRevisionError::IdentityUnchanged to write nothing,
// or any other error to refuse. An identity that is absent or deleted is
// refused with IamRevisionError::IdentityGone.
pub struct IamIdentityEdit {
    pub user_identity: UserIdentity, // the record written, or found unchanged
    pub access_key: String,
    pub edit: Box<dyn Fn(&mut UserIdentity) -> Result<()> + Send + Sync>,
    pub unchanged: bool,
}
