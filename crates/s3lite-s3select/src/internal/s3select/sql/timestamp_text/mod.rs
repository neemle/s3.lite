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
pub(crate) use sql_timestamp::{format_sql_timestamp, parse_sql_timestamp};

use part::{Part};
