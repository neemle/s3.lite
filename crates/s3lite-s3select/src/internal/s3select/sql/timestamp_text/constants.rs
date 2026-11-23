use anyhow::anyhow;
use crate::prelude::{Error, Result};
use chrono::{Datelike, NaiveDate, TimeZone, Timelike};
use crate::internal::s3select::sql::timestamp_text::Part::{
    Day, Fraction, Hour, Literal, Minute, Month, Second, SecondBeforeFraction, Year, Zone,
};
use crate::internal::s3select::sql::timestamp_text::layout::Layout;

pub(crate) const LAYOUT_YEAR: &str = "2006T";

pub(crate) const LAYOUT_MONTH: &str = "2006-01T";

pub(crate) const LAYOUT_DAY: &str = "2006-01-02T";

pub(crate) const LAYOUT_MINUTE: &str = "2006-01-02T15:04Z07:00";

pub(crate) const LAYOUT_SECOND: &str = "2006-01-02T15:04:05Z07:00";

pub(crate) const LAYOUT_NANOSECOND: &str = "2006-01-02T15:04:05.999999999Z07:00";

/// The layouts in the order they are tried.
pub(super) static LAYOUTS: [Layout; 6] = [
    Layout { text: LAYOUT_YEAR, parts: &[Year, Literal("T")] },
    Layout { text: LAYOUT_MONTH, parts: &[Year, Literal("-"), Month, Literal("T")] },
    Layout { text: LAYOUT_DAY, parts: &[Year, Literal("-"), Month, Literal("-"), Day, Literal("T")] },
    Layout { text: LAYOUT_MINUTE, parts: &[Year, Literal("-"), Month, Literal("-"), Day, Literal("T"), Hour, Literal(":"), Minute, Zone] },
    Layout {
        text: LAYOUT_SECOND,
        parts: &[Year, Literal("-"), Month, Literal("-"), Day, Literal("T"), Hour, Literal(":"), Minute, Literal(":"), Second, Zone],
    },
    Layout {
        text: LAYOUT_NANOSECOND,
        parts: &[
            Year,
            Literal("-"),
            Month,
            Literal("-"),
            Day,
            Literal("T"),
            Hour,
            Literal(":"),
            Minute,
            Literal(":"),
            SecondBeforeFraction,
            Fraction,
            Zone,
        ],
    },
];
