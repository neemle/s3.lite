use anyhow::anyhow;
use crate::prelude::{Error, Result};
use chrono::{Datelike, NaiveDate, TimeZone, Timelike};
use crate::internal::s3select::sql::timestamp_text::Part::{
    Day, Fraction, Hour, Literal, Minute, Month, Second, SecondBeforeFraction, Year, Zone,
};

/// A timestamp with the zone offset it was written with.
pub(crate) type Time = chrono::DateTime<chrono::FixedOffset>;
