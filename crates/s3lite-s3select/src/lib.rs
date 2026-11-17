//! s3lite-s3select: S3 Select (`SelectObjectContent`) of s3.lite. A request document plus an object become a
//! stream of AWS event-stream messages: `Records` (the selected rows), `Progress`, `Stats`, `Continuation`, `End`
//! or an error message. Rank R3: the crate depends on `s3lite-gostd` (io, xml, csv parser, S2, net/http shims),
//! `s3lite-kernel` (ioutil, byte pools, env) and `s3lite-config` (the `on`/`off` switch constants) only. It knows
//! nothing about HTTP routing, IAM or storage: the caller hands in the request body, a seekable object reader and a
//! response writer. The application crate `s3lite-services` keeps the old paths alive with one-line re-exports
//! (`internal::s3select`, `vendor::{parquetgo, participle, simdjson}`).
//!
//! # Public contract
//!
//! The ported Go names are frozen (`internal::s3select::..`). The call sequence of one request is
//!
//! 1. [`internal::s3select::NewS3Select`] decodes and validates the `SelectObjectContentRequest` XML (expression,
//!    `ExpressionType` must be `SQL`, input and output serialization, optional `ScanRange` and `RequestProgress`)
//!    and parses the SQL. Any failure is a typed select error: [`internal::s3select::AsSelectError`] gives
//!    `(code, message, http status)` (`ParseSelectFailure`, `InvalidExpressionType`, `MalformedXML`, ...), every other
//!    error is an internal error of the caller.
//! 2. `S3Select::Open` takes a `ReadSeekCloser` (see [`internal::s3select::NewObjectReadSeekCloser`], a lazily
//!    re-opened object segment reader), applies the scan range, wraps the decompressor for `CompressionType`
//!    (`NONE`, `GZIP`, `BZIP2`, `ZSTD`, `LZ4`, `S2`, `SNAPPY`) and builds the record reader of the input format.
//! 3. `S3Select::Evaluate` evaluates the statement for every record and writes the event stream to a
//!    `ResponseWriter`. Errors that occur after the first byte are reported **in the stream** (an `error` message
//!    with `:error-code` / `:error-message`, no `Stats`), never as `Err`; the only `Err` is a [`internal::s3select::GoPanic`],
//!    the port of a Go runtime panic (index out of range in the CSV output quote handling), which the caller answers
//!    with a 500 before the stream started.
//! 4. `S3Select::Close` closes the object.
//!
//! ## Formats
//!
//! | Direction | Formats |
//! |---|---|
//! | Input | CSV (`FileHeaderInfo` USE / IGNORE / NONE, field, record, quote, escape, comment characters, quoted record delimiter), JSON (`LINES` and `DOCUMENT`; nested objects and arrays are addressable by path), Parquet (flat and nested columns, lists and maps; needs the cargo feature `parquet` **and** the server switch `S3LITE_API_SELECT_PARQUET=on`; an offset or scan range is rejected) |
//! | Output | CSV (quote fields, delimiters, escape) and JSON (record delimiter) |
//! | Compression | gzip, bzip2, zstd, lz4 frames, S2 and Snappy streams on input; results are never compressed |
//!
//! ## SQL subset
//!
//! `SELECT` list (`*`, columns, `alias.path`, `s._1` positional columns, `CAST`, arithmetic, `COALESCE`,
//! `NULLIF`), `FROM S3Object[ alias]` with JSON path suffixes (`.a.b`, `[0]`, `[*]`), `WHERE` (comparison,
//! `AND` / `OR` / `NOT`, `IN`, `BETWEEN`, `LIKE ... ESCAPE`, `IS [NOT] NULL / MISSING`), aggregates `COUNT`, `SUM`,
//! `AVG`, `MIN`, `MAX`, `LIMIT`, string functions (`SUBSTRING`, `TRIM`, `CHAR_LENGTH`, `LOWER`, `UPPER`) and `UTCNOW`.
//! `TO_TIMESTAMP`, `TO_STRING`, `DATE_ADD`, `DATE_DIFF` and `EXTRACT` parse but are answered with the `InvalidQuery`
//! error "Function is not yet implemented", as the Go server does; `CAST AS DECIMAL` fails at run time. No `JOIN`,
//! `GROUP BY` or `ORDER BY`. The grammar is the participle grammar of the Go server (`vendor::participle` is its
//! lexer and parser engine); `sql::ParseSelectStatement` is the parser entry point. The verdict, the error code
//! and the error text of 2791 queries are pinned against the Go parser (`tests/it/sql_diff.rs`).
//! The parser is recursive, so nesting is bounded: more than 32 levels of `(` / `[` (sub-expressions, function calls,
//! lists) or 200 consecutive `NOT`s is a `ParseSelectFailure` ("expression is nested too deeply"), where the Go
//! server would parse on; without the bound ~100 levels aborted the process with a stack overflow.
//!
//! ## Wire rules
//!
//! The event-stream framing (prelude, header encoding, CRC-32), the event names, the XML `Stats` / `Progress`
//! documents and the S3 error codes are AWS standards. `tests/it/e2e_go.rs` pins the answers of 2224 requests
//! (all formats, compressions, error paths) against what the Go server produced. Records are flushed in
//! batches of up to 100 rows (1 row for aggregates); one output record may not exceed 1 MiB
//! (`OverMaxRecordSize`).
//!
//! # Features
//!
//! `parquet` (default on) compiles the Parquet reader and `vendor::parquetgo` (the `parquet` crate). Without it the
//! format is still parsed from the request but opening a Parquet object fails with an error; the crate then builds
//! without the `parquet` dependency tree (`cargo check -p s3lite-s3select --no-default-features`).
//!
//! # Hooks, global state and panics
//!
//! * Process-wide state: the `S3LITE_API_SELECT_PARQUET` switch is read once (lazy static), and a pool of 1 MiB
//!   output buffers is shared by all requests.
//! * The crate spawns no tasks. `Evaluate` is async only because the response writer is.
//! * Malformed input must not panic: bad SQL, CSV, JSON, compressed streams and Parquet files end in a request
//!   error or an error message in the stream (`tests/it/panics.rs`, `tests/parquet_on.rs`). Panics in the
//!   response writer or the object reader of the caller propagate to the caller.
//!
//! # Moved here from the monolith
//!
//! `internal::s3select`, `vendor::{participle, simdjson, parquetgo}` and the five Go-parity tests with their
//! fixtures. The two names of `internal::http` the framing needs (`ResponseWriter`, `Flush`) are local to this
//! crate (`internal/mod.rs`), so it does not depend on the HTTP crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_kernel::domain;
mod prelude;

pub mod internal;
pub mod vendor;
pub(crate) mod pkg {
    pub use s3lite_kernel::pkg::env;
}
