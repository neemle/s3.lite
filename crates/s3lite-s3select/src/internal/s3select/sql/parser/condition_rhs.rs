use crate::internal::s3select::sql::parser::Compare;
use crate::internal::s3select::sql::parser::Like;
use crate::internal::s3select::sql::parser::Between;
use crate::internal::s3select::sql::parser::In;

// ConditionRHS represents the right-hand-side of Compare, Between, In or Like expressions.
#[derive(Debug, Clone)]
pub(crate) enum ConditionRHS {
    Compare(Compare),
    Between(Between),
    In(In),
    Like(Like),
}
