use crate::internal::s3select::sql::parser::SelectExpression;
use crate::internal::s3select::sql::parser::TableExpression;
use crate::internal::s3select::sql::parser::Expression;
use crate::internal::s3select::sql::parser::LitValue;

// The `parser:"..."` struct tags of the reference's are kept in part_03_grammar.rs: the participle engine compiled
// from them decides which statements the reference accepts and what it says about the others, and the hand written
// parser in vendor::participle builds the AST below for the statements the engine accepted. The AST has one type per
// alternative of the grammar (enums where the reference's struct has one optional field per alternative), so that no
// state a parse cannot produce is representable.

// Select is the top level AST node type
#[derive(Debug, Clone)]
pub(crate) struct Select {
    pub(crate) expression: SelectExpression,
    pub(crate) from: TableExpression,
    pub(crate) where_: Option<Expression>,
    pub(crate) limit: Option<LitValue>,
}
