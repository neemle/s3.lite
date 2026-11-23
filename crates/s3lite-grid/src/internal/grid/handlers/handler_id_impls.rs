use crate::internal::grid::msg::HandlerID;
use crate::internal::grid::handlers::constants_handler::{HANDLER_INVALID, HANDLER_LAST, HANDLER_TEST, HANDLER_TEST2};

impl HandlerID {
pub fn valid(&self) -> bool {
        *self != HANDLER_INVALID && *self < HANDLER_LAST
    }

pub fn is_test_handler(&self) -> bool {
        *self >= HANDLER_TEST && *self <= HANDLER_TEST2
    }
}
