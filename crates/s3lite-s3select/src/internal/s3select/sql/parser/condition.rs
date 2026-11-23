use crate::internal::s3select::sql::parser::ConditionOperand;

// Condition represents a negation or a condition operand
#[derive(Debug, Clone)]
pub(crate) enum Condition {
    Operand(ConditionOperand),
    Not(Box<Condition>),
}
