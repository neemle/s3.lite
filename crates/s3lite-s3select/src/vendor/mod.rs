//! Vendor namespace of this crate: the three engines the S3 Select SQL front end and the Parquet/JSON readers are
//! built on (the CSV parser, the SQL grammar engine, the JSON reader) and the Go time layouts live here.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

#[cfg(feature = "parquet")]
pub mod parquetgo;
pub mod csvparser;
pub mod participle;
pub mod simdjson;
pub mod time;
