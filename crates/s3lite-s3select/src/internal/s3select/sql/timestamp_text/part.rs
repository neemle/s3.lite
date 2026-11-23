use anyhow::anyhow;
use crate::prelude::{Error, Result};
use chrono::{Datelike, NaiveDate, TimeZone, Timelike};
use crate::internal::s3select::sql::timestamp_text::Part::{
    Day, Fraction, Hour, Literal, Minute, Month, Second, SecondBeforeFraction, Year, Zone,
};

/// One element of a layout.
#[derive(Clone, Copy)]
pub(super) enum Part {
    /// `2006`
    Year,
    /// `01`
    Month,
    /// `02`
    Day,
    /// `15`
    Hour,
    /// `04`
    Minute,
    /// `05` of a layout without fractional seconds: the value may still carry them
    Second,
    /// `05` followed by `.999999999`
    SecondBeforeFraction,
    /// `.999999999`: optional fractional seconds
    Fraction,
    /// `Z07:00`
    Zone,
    /// text that must match as it is
    Literal(&'static str),
}
