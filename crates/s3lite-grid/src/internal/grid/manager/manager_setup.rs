use crate::internal::grid::grid::{ConnDialer, ValidateTokenFn};
use crate::internal::grid::manager::AuthFn;

// The options a manager cannot work without.
pub(super) struct ManagerSetup {
    pub(super) auth_token: ValidateTokenFn,
    pub(super) dialer: ConnDialer,
    pub(super) auth_fn: AuthFn,
}
