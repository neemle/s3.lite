use crate::cmd::rest_kit::AdminErr;

pub(super) type Failable<T> = std::result::Result<T, AdminErr>;


