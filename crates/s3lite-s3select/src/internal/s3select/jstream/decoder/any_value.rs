use crate::prelude::Error;

// what `any` decodes: the value and the error if there is one
pub(super) type AnyValue = (serde_json::Value, Option<Error>);
