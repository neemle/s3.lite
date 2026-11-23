use crate::cmd::*;
use crate::cmd::rest_kit::AdminErr;

pub(super) type PoolsResult<'a> = std::result::Result<&'a dyn PoolAdministrationHandle, AdminErr>;
