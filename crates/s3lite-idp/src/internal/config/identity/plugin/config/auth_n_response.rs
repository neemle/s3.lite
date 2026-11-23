use crate::internal::config::identity::plugin::config::AuthNSuccessResponse;
use crate::internal::config::identity::plugin::config::AuthNErrorResponse;

// AuthNResponse - represents a result of the authentication operation.
#[derive(Clone, Default)]
pub struct AuthNResponse {
    pub success: Option<AuthNSuccessResponse>,
    pub failure: Option<AuthNErrorResponse>,
}
