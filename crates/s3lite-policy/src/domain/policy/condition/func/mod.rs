//! Function and Functions (func.go).

mod function;
mod functions;
mod into_function_list;
mod functions_marshal;
mod ctor;
mod constants;

pub use function::Function;
pub use functions::Functions;
pub use into_function_list::IntoFunctionList;
pub use functions_marshal::new_functions;
pub(crate) use functions_marshal::new_function;

use functions_marshal::{marshal_keys};
use ctor::{Ctor};
use constants::{CONDITION_FUNC_MAP};
