
#![warn(unused_must_use)]

mod err_handle;
mod string_cast;
mod func_expr_impls;
mod constants;
mod expression_impls;

#[cfg(test)]
mod cast_tests;

pub(crate) use err_handle::err_cast_failure;

