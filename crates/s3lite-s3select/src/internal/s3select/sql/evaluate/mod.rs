//! PORT OF go-src/internal/s3select/sql/evaluate.go (512 lines)

#![warn(unused_must_use)]

mod err_like;
mod aliased_expression_impls;
mod expression_impls;
mod and_condition_impls;
mod condition_impls;
mod condition_operand_impls;
mod between_impls;
mod like_impls;
mod list_expr_impls;
mod constants;
mod in_impls;
mod operand_impls;
mod mult_op_impls;
mod unary_term_impls;
mod json_path_impls;
mod primary_term_impls;
mod lit_value_impls;

pub(crate) use err_like::{err_expected_bool, err_like_invalid_escape, err_like_non_str_arg, json_to_value};
pub(crate) use constants::FLOAT_CMP_TOLERANCE;

use err_like::{in_element_equals, like_text, truth_of};
