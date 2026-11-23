use crate::*;

#[derive(Default, Clone)]
pub struct IamGroupRevocation {
    pub group_info: GroupInfo, // embedded
    pub retained: bool,
    pub require_empty: bool,
}
