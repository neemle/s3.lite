use crate::internal::s3select::sql::parser::ObjectKey;

// JSONPathElement represents a keypath component
#[derive(Debug, Clone)]
pub(crate) enum JSONPathElement {
    // ['name'] and .name forms
    Key(ObjectKey),
    // [3] form
    Index(i64),
    // .* form
    ObjectWildcard,
    // [*] form
    ArrayWildcard,
}
