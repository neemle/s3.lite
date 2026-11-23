//! Decoding from byte slices: every `read_*` returns the value and the bytes after it.

mod read_bytes;
mod read_bytes_2;
mod constants;

pub use read_bytes::{
    read_array_header_bytes, read_bool_bytes, read_bytes_bytes, read_bytes_header, read_bytes_zc,
    read_exact_bytes, read_int32_bytes, read_int64_bytes, read_int_bytes, read_map_header_bytes,
    read_map_key_zc, read_nil_bytes, read_string_bytes, read_uint64_bytes,
};
pub use read_bytes_2::{
    is_nil, read_duration_bytes, read_float32_bytes, read_float64_bytes, read_go_time_bytes,
    read_time_bytes, read_uint32_bytes, read_uint8_bytes, read_uint_bytes, skip, unsafe_string,
};

use read_bytes::{be16, be32, be64, need, read_str_header};
use constants::{MAX_SKIP_DEPTH};
