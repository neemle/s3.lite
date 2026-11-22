//! Vendor namespace of this crate: the two engines the S3 Select SQL front end and the CSV reader are built on (the CSV
//! parser and the SQL grammar engine).
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) mod csvparser;
pub(crate) mod participle;
