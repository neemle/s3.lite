//! Condition functions: construction, validation, evaluation, text and JSON forms.

mod string_ip;
mod date_function;
mod functions_constructors;

use string_ip::{ev, func, ip_key, owned, rejected, strs, user};
use date_function::{secure};
