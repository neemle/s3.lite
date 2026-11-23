use std::fmt::Write as _;
use crate::domain::policy::gojson::scan_err::ScanErr;

pub(super) type SR<T> = Result<T, ScanErr>;
