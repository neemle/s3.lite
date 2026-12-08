use crate::internal::s3select::sql::value::CmpOp;

// CompareOperator is the operator of a comparison as written in the statement. `<>` parses, but the reference has no
// implementation of it: evaluating it is an error. IS and IS NOT test for null and missing, and compare like = and !=
// otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompareOperator {
    Cmp(CmpOp),
    Is,
    IsNot,
    NotEqualAngle,
}

impl CompareOperator {
// the operator of one of the comparison symbols of the grammar
    pub(crate) fn from_symbol(symbol: &str) -> CompareOperator {
        match symbol {
            "<" => CompareOperator::Cmp(CmpOp::Lt),
            "<=" => CompareOperator::Cmp(CmpOp::Lte),
            ">" => CompareOperator::Cmp(CmpOp::Gt),
            ">=" => CompareOperator::Cmp(CmpOp::Gte),
            "=" => CompareOperator::Cmp(CmpOp::Eq),
            "!=" => CompareOperator::Cmp(CmpOp::Ineq),
            _ => CompareOperator::NotEqualAngle,
        }
    }
}
