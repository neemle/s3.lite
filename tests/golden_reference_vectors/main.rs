//! Byte vectors captured from the reference implementation (DOS-83 oracle). The vectors in
//! tests/fixtures/reference_oracle/reference_vectors.json are produced by a scratch test of the reference
//! (the oracle program in scripts/reference_oracle/programs/) that msgp-encodes fixed populated values. Every
//! vector is checked twice:
//!   * decode(the reference bytes) -> encode must give the same bytes (the decoder accepts what the reference writes and the
//!     encoder is canonical);
//!   * the same value built in Rust must encode to exactly the reference bytes (the encoder is what the reference would write).
//! Maps in the vectors have at most one entry because the reference map iteration (and therefore msgp output) is unordered.

macro_rules! msgp_vector {
    ($name:expr_2021, $t:ty, $value:expr_2021) => {
        check_msgp_vector::<$t, _, _, _>($name, $value, <$t>::marshal_msg, <$t>::unmarshal_msg)
    };
}

#[path = "../golden_common/compat.rs"]
mod compat;
#[path = "../vendor_fixture/mod.rs"]
mod vendor_fixture;
mod constants;
mod vectors_info;
mod file_info;
mod reference_vectors;
mod file_info_spec;

