use crate::internal::s3select::sql::parser::Identifier;

// ObjectKey is a type for parsed strings occurring in key paths
#[derive(Debug, Clone)]
pub(crate) enum ObjectKey {
    // ['name']
    Lit(String),
    // .name
    Id(Identifier),
}
