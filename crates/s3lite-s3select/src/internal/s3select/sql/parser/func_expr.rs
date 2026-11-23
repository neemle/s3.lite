use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::expression::Expression;
use crate::internal::s3select::sql::parser::simple_func::SimpleFunc;
use crate::internal::s3select::sql::parser::cast_func::CastFunc;
use crate::internal::s3select::sql::parser::substring_func::SubstringFunc;
use crate::internal::s3select::sql::parser::extract_func::ExtractFunc;
use crate::internal::s3select::sql::parser::trim_func::TrimFunc;
use crate::internal::s3select::sql::parser::date_add_func::DateAddFunc;
use crate::internal::s3select::sql::parser::date_diff_func::DateDiffFunc;

// FuncExpr represents a function call
#[derive(Debug, Clone)]
pub(crate) enum FuncExpr {
    // the functions with simple expression arguments (any number of them: the analysis checks the count)
    Simple(SimpleFunc, Vec<Expression>),
    // COUNT(*) and the number of the rows it has counted
    CountStar(RefCell<i64>),
    // COUNT(expression) and the number of the rows with a value
    Count(Expression, RefCell<i64>),
    // AVG, MAX, MIN and SUM of an expression
    Aggregate(Aggregate),
    Cast(CastFunc),
    Substring(SubstringFunc),
    Extract(ExtractFunc),
    Trim(TrimFunc),
    DateAdd(DateAddFunc),
    DateDiff(DateDiffFunc),
}
