use crate::internal::s3select::sql::parser::ConditionRHS;
use crate::internal::s3select::sql::parser::Operand;

// ConditionOperand is a operand followed by an optional operation expression.
#[derive(Debug, Clone)]
pub(crate) struct ConditionOperand {
    pub operand: Operand,
    pub condition_rhs: Option<ConditionRHS>,
}
