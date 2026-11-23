use crate::internal::s3select::sql::parser::AliasedExpression;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::Value;
use crate::prelude::Result;

// AST Node Evaluation functions
//
// During evaluation, the query is known to be valid, as analysis is
// complete. The only errors possible are due to value type
// mismatches, etc.
//
// If an aggregation node is present as a descendant (when
// e.prop.isAggregation is true), we call evalNode on all child nodes,
// check for errors, but do not perform any combining of the results
// of child nodes. The final result row is returned after all rows are
// processed, and the `getAggregate` function is called.

impl AliasedExpression {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        self.expression.eval_node(record, table_alias)
    }
}
