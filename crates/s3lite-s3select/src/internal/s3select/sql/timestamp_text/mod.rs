//! The text form of SQL timestamps: the six layouts S3 Select accepts, parsed the way Go's `time.Parse` does, error
//! texts included (`parsing time "x" as "2006-01-02T15:04:05.999999999Z07:00": cannot parse "x" as "2006"`).

#[cfg(test)]
mod tests;

mod time;
mod constants;
mod part;
mod layout;
mod sql_timestamp;
mod fields;
mod text_parser;

pub(crate) use time::Time;
pub(crate) use constants::{LAYOUT_DAY, LAYOUT_MINUTE, LAYOUT_MONTH, LAYOUT_NANOSECOND, LAYOUT_SECOND, LAYOUT_YEAR};
pub(crate) use sql_timestamp::{format_sql_timestamp, parse_sql_timestamp};

use constants::{LAYOUTS};
use part::{Part};
use layout::{Layout};
use sql_timestamp::{decimal, go_quote};
use fields::{Fields};
use text_parser::{TextParser};
