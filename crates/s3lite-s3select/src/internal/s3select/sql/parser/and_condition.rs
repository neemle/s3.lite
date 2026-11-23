use crate::internal::s3select::sql::parser::Condition;

// AndCondition represents logical conjunction of clauses
#[derive(Debug, Clone)]
pub(crate) struct AndCondition {
    pub condition: Vec<Condition>,
}
