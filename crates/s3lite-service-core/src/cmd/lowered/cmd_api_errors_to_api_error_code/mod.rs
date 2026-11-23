//! Items lowered out of `cmd/api_errors/part_04_to_api_error_code` so that the crates form a DAG (services split, phase A).

// A row that matches a sentinel error value.
macro_rules! by_value {
    ($sentinel:expr => $code:expr) => {
        Rule { matches: |probe| probe.has(&$sentinel), code: $code }
    };
}

// A row that matches an error type.
macro_rules! by_type {
    ($typed:ty => $code:expr) => {
        Rule { matches: |probe| probe.is_typed::<$typed>(), code: $code }
    };
}

mod rule;
mod error_probe;
mod constants;
mod api_error;

pub use rule::Rule;
pub use error_probe::ErrorProbe;
pub use constants::{NO_ERROR, SENTINEL_RULES, TYPED_RULES};
pub use api_error::to_api_error_code;
