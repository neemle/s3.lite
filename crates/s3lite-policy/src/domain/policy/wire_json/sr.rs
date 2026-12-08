use crate::domain::policy::wire_json::ScanErr;

pub(super) type SR<T> = Result<T, ScanErr>;
