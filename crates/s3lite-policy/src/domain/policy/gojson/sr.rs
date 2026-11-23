use crate::domain::policy::gojson::ScanErr;

pub(super) type SR<T> = Result<T, ScanErr>;
