use crate::*;

// What the reads under the listing lock decided: a strictly absent source makes the newest copy of any pool the answer.
pub struct CurrentState {
    pub(super) current_only: bool,
    pub(super) current: Option<FileInfo>,
}
