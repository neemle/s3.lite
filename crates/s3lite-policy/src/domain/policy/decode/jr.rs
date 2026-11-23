use crate::domain::policy::gojson::JsonErr;

pub(super) type JR<T> = std::result::Result<T, JsonErr>;
