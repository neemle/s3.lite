use anyhow::anyhow;
use crate::prelude::{Error, Result};
use chrono::{Datelike, NaiveDate, TimeZone, Timelike};
use crate::internal::s3select::sql::timestamp_text::Part::{
    Day, Fraction, Hour, Literal, Minute, Month, Second, SecondBeforeFraction, Year, Zone,
};
use crate::internal::s3select::sql::timestamp_text::part::Part;

/// A layout of the SQL timestamp text form: its Go layout text and its elements.
pub(super) struct Layout {
    pub(super) text: &'static str,
    pub(super) parts: &'static [Part],
}
