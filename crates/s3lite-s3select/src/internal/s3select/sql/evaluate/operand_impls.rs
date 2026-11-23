use crate::internal::s3select::sql::parser::Operand;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::Value;
use crate::prelude::Result;

impl Operand {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        let mut lval = self.left.eval_node(record, table_alias)?;

        // Process remaining child nodes - result must be
        // numeric. This AST node is for terms separated by + or -
        // symbols.
        for (op, term) in self.right.iter() {
            let mut rval = term.eval_node(record, table_alias)?;
            lval.arith_op(*op, &mut rval)?;
        }
        Ok(lval)
    }
}
