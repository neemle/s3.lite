use crate::internal::s3select::sql::parser::Between;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::{
    CmpOp, Value, from_bool,
};
use crate::prelude::Result;

impl Between {
pub(super) fn eval_between_node(&self, record: Option<&dyn Record>, arg: &mut Value, table_alias: &str) -> Result<Box<Value>> {
        let mut st_val = self.start.eval_node(record, table_alias)?;

        let mut end_val = self.end.eval_node(record, table_alias)?;

        let part1 = st_val.compare_cmp(CmpOp::Lte, arg)?;

        let part2 = arg.compare_cmp(CmpOp::Lte, &mut end_val)?;

        Ok(from_bool((part1 && part2) != self.not))
    }
}
