use crate::prelude::Error;
use crate::internal::logger::console::fatal;

pub(super) fn fatal_if_option(error: Option<&Error>, message: &str, data: &[&dyn std::fmt::Display]) {
    let Some(error) = error else { return };
    fatal(error, message, data);
}
