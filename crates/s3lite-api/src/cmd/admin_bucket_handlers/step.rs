use crate::cmd::rest_kit::AdminErr;

pub(super) type Step<T> = std::result::Result<T, AdminErr>;
