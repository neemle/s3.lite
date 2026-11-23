//! PORT OF go-src/internal/s3select/sql/parser.go (375 lines)

#![warn(unused_must_use)]

macro_rules! f {
    ($name:expr, $tag:expr, $target:expr) => {
        FieldDef { name: $name, tag: $tag, target: $target, conv: None }
    };
}

macro_rules! fc {
    ($name:expr, $tag:expr, $conv:expr) => {
        FieldDef { name: $name, tag: $tag, target: None, conv: Some($conv) }
    };
}

mod select;
mod select_expression;
mod table_expression;
mod identifier;
mod object_key;
mod json_path_element;
mod json_path;
mod aliased_expression;
mod expression;
mod list_expr;
mod and_condition;
mod condition;
mod condition_operand;
mod condition_rhs;
mod compare;
mod like;
mod between;
mod in_items;
mod operand;
mod mult_op;
mod unary_term;
mod primary_term;
mod func_expr;
mod simple_func;
mod cast_func;
mod cast_type;
mod substring_func;
mod extract_func;
mod extract_part;
mod time_part;
mod trim_func;
mod trim_where;
mod date_add_func;
mod date_diff_func;
mod lit_value;
mod constants;

pub(crate) use select::Select;
pub(crate) use select_expression::SelectExpression;
pub(crate) use table_expression::TableExpression;
pub(crate) use identifier::Identifier;
pub(crate) use object_key::ObjectKey;
pub(crate) use json_path_element::JSONPathElement;
pub(crate) use json_path::JSONPath;
pub(crate) use aliased_expression::AliasedExpression;
pub(crate) use expression::Expression;
pub(crate) use list_expr::ListExpr;
pub(crate) use and_condition::AndCondition;
pub(crate) use condition::Condition;
pub(crate) use condition_operand::ConditionOperand;
pub(crate) use condition_rhs::ConditionRHS;
pub(crate) use compare::Compare;
pub(crate) use like::Like;
pub(crate) use between::Between;
pub(crate) use in_items::In;
pub(crate) use operand::Operand;
pub(crate) use mult_op::MultOp;
pub(crate) use unary_term::UnaryTerm;
pub(crate) use primary_term::PrimaryTerm;
pub(crate) use func_expr::FuncExpr;
pub(crate) use simple_func::SimpleFunc;
pub(crate) use cast_func::CastFunc;
pub(crate) use cast_type::CastType;
pub(crate) use substring_func::SubstringFunc;
pub(crate) use extract_func::ExtractFunc;
pub(crate) use extract_part::ExtractPart;
pub(crate) use time_part::TimePart;
pub(crate) use trim_func::TrimFunc;
pub(crate) use trim_where::TrimWhere;
pub(crate) use date_add_func::DateAddFunc;
pub(crate) use date_diff_func::DateDiffFunc;
pub(crate) use lit_value::LitValue;
pub(crate) use constants::{SQL_LEXER, SQL_PARSER};
pub use constants::GRAMMAR;
