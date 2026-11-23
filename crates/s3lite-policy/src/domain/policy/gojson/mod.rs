//! gojson - the parts of Go's encoding/json (and fmt) the policy engine's observable behaviour depends on.
//!
//! The reference is Go 1.27, whose encoding/json is the v1 API on top of json/v2 (`goexperiment.jsonv2` is on by
//! default): the scanner is the jsontext decoder with its messages (mapped back to the v1 wording), decoding keeps
//! going after a semantic error and reports the first one, and an UnmarshalTypeError carries the JSON-pointer path of
//! the value. This module has the scanner (with a value tree that keeps duplicate keys, their order and the input
//! range of every value), the decode error context, Go's string unquoting, `%v` of a decoded `interface{}` and the
//! string escaping of `json.Marshal`.

mod k;
mod node;
mod scan_err;
mod sr;
mod rune_quote;
mod format_marshaler;
mod frame;
mod sc;
mod constants;
mod json_err;
mod dec;

pub use k::K;
pub use node::Node;
pub use scan_err::ScanErr;
pub use rune_quote::{
    decode_first, go_quote, go_string_from_bytes, marshal_string, parse_first, sprint_float,
    sprint_node, unmarshal_node, valid,
};
pub use format_marshaler::{field_index, fold_eq, marshaler_err};
pub use json_err::JsonErr;
pub use dec::Dec;

use sr::{SR};
use rune_quote::{bad_at, has_escaped_utf16_prefix, invalid_escape};
use format_marshaler::{format_g, pointer_token};
use frame::{Frame};
use sc::{Sc};
use constants::{MAX_DEPTH};
