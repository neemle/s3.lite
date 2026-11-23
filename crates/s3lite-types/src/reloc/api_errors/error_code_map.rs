use super::{
    APIError, APIErrorCode, ERR_AUTHORIZATION_HEADER_MALFORMED, ERR_INTERNAL_ERROR,
};
use crate::prelude::Error;
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct ErrorCodeMap(pub HashMap<APIErrorCode, APIError>);

impl std::ops::Deref for ErrorCodeMap {
    type Target = HashMap<APIErrorCode, APIError>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl ErrorCodeMap {
    /// The `APIError` of `errCode` (`ErrInternalError` when the code has no entry), the description extended with `err`
    /// when given. When `region` is not empty the malformed-authorization-header description names the expected region.
    /// The root crate's `ToAPIErr` / `ToAPIErrWithErr` call this with the configured site region.
    pub fn to_api_err_with_region(&self, err_code: APIErrorCode, err: Option<&Error>, region: &str) -> APIError {
        let mut api_err = match self.get(&err_code) {
            Some(error) => error.clone(),
            None => self.get(&ERR_INTERNAL_ERROR).cloned().unwrap_or_default(),
        };
        if let Some(err) = err {
            api_err.description = format!("{} ({})", api_err.description, err);
        }
        if region != ""
            && err_code == ERR_AUTHORIZATION_HEADER_MALFORMED {
                api_err.description = format!("The authorization header is malformed; the region is wrong; expecting '{}'.", region);
                return api_err;
            }
        api_err
    }
}

// maxEConfigJSONSize - max size of an encrypted admin config JSON body (Go `cmd/admin-handlers.go`; used by the
// ErrAdminConfigTooLarge description below, `cmd::admin_handlers` re-exports it).
pub const MAX_E_CONFIG_JSON_SIZE: usize = 262272;
