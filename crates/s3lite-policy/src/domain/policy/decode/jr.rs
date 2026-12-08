use crate::domain::policy::wire_json::JsonErr;

pub(super) type JR<T> = std::result::Result<T, JsonErr>;
