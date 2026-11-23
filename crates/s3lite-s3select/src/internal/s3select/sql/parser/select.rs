use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::select_expression::SelectExpression;
use crate::internal::s3select::sql::parser::table_expression::TableExpression;
use crate::internal::s3select::sql::parser::expression::Expression;
use crate::internal::s3select::sql::parser::lit_value::LitValue;

// The `parser:"..."` struct tags of Go's parser.go are kept in part_03_grammar.rs: the participle engine compiled from
// them decides which statements Go accepts and what it says about the others, and the hand written parser in
// vendor::participle builds the AST below for the statements the engine accepted. The AST has one type per
// alternative of the grammar (enums where Go's struct has one optional field per alternative), so that no state a
// parse cannot produce is representable.

// Select is the top level AST node type
#[derive(Debug, Clone)]
pub(crate) struct Select {
    pub(crate) expression: SelectExpression,
    pub(crate) from: TableExpression,
    pub(crate) where_: Option<Expression>,
    pub(crate) limit: Option<LitValue>,
}
