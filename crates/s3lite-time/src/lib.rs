//! s3lite-time: durations as the reference prints, parses and stores them.
//!
//! * [`parse_duration`], [`parse_signed_duration`], [`parse_duration_nanos`]: `time.ParseDuration` (units ns, us, ms, s,
//!   m, h; same overflow rules and error texts); [`duration_syntax::parse_duration_wire`] is the shared parser (also used by the
//!   `d` / `w` extension of `pkg/xtime`).
//! * [`SignedDuration`]: `time.Duration` (an `i64` nanosecond count, JSON as that integer) for the settings where the sign is
//!   part of the behaviour; [`duration_string`] prints a std duration like `Duration.String()`.
//! * [`nanos_duration`]: serde adapter for fields the reference wrote as an integer nanosecond count.
//! * [`Timestamp`]: `time.Time` value semantics on chrono (year-1 zero value, RFC3339Nano text without trailing zeros);
//!   [`rfc3339_field`] is the serde adapter for fields that name it explicitly.
//!
//! Rank R0: the crate depends on no other s3lite crate.

pub mod duration;
pub mod nanos_duration;
pub mod rfc3339_field;
pub mod duration_syntax;
pub mod timestamp;

pub use timestamp::{Timestamp, ZERO_TIME_UNIX};
pub use duration::{duration_string, parse_duration, parse_duration_nanos, parse_signed_duration, SignedDuration};

#[cfg(test)]
mod dos295_verify {
    // TEMPORARY, DOS-295 verification of main-compare only; removed before the pull request leaves draft.
    #[test]
    fn dos295_marker_must_be_absent() {
        let marker = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.dos295_fail");
        assert!(!marker.exists(), "marker file present");
    }
}
