//! Byte vectors captured from the real Go implementation (DOS-83 oracle). The vectors in
//! tests/fixtures/go_oracle/go_vectors.json are produced by scripts/gen_go_oracle.sh, which runs a scratch Go test
//! (scripts/go_oracle/go/zz_oracle_vectors_test.go, compiled into package cmd of go-src via `go test -overlay`) that
//! msgp-encodes fixed populated values. Every vector is checked twice:
//!   * decode(Go bytes) -> encode must give the same bytes (the decoder accepts what Go writes and the encoder is canonical);
//!   * the same value built in Rust must encode to exactly the Go bytes (the encoder is what Go would write).
//! Maps in the vectors have at most one entry because Go map iteration (and therefore msgp output) is unordered.

macro_rules! msgp_vector {
    ($name:expr_2021, $t:ty, $value:expr_2021) => {
        check_msgp_vector::<$t, _, _, _>($name, $value, <$t>::marshal_msg, <$t>::unmarshal_msg)
    };
}

mod constants;
mod vectors_info;
mod file_info;
mod go_vectors;
mod file_info_spec;

use constants::{CONTAINER_DD1, CONTAINER_DD2, CONTAINER_VID1, CONTAINER_VID2, CONTAINER_VID3, ETAG1, HELLO, VECTORS};
use vectors_info::{erasure_info, file_info_replication_state, file_info_trailer, first_diff, mt, vec_bytes};
use file_info_spec::{FileInfoSpec};
