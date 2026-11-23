use crate::internal::s3select::sql::parser::{
    ConditionOperand, ConditionRHS,
};
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::{
    Value, from_bool,
};
use crate::prelude::Result;

impl ConditionOperand {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        let mut op_val = self.operand.eval_node(record, table_alias)?;

        // Need to evaluate the ConditionRHS
        match &self.condition_rhs {
            None => Ok(op_val),
            Some(ConditionRHS::Compare(compare)) => {
                let mut cmp_right = compare.operand.eval_node(record, table_alias)?;
                let matched = op_val.compare_op(compare.operator, &mut cmp_right)?;
                Ok(from_bool(matched))
            }
            Some(ConditionRHS::Between(between)) => between.eval_between_node(record, &mut op_val, table_alias),
            Some(ConditionRHS::Like(like)) => like.eval_like_node(record, &mut op_val, table_alias),
            Some(ConditionRHS::In(in_)) => in_.eval_in_node(record, &mut op_val, table_alias),
        }
    }
}
