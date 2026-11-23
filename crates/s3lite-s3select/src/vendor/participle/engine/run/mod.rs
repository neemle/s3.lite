//! nodes.go / context.go / parser.go: parsing with lookahead branches and deepest-error tracking.

mod val;
mod out;
mod p_err;
mod pr;
mod step;
mod p_ctx;
mod std_deferred;
mod constants;
mod parse_append;

pub use parse_append::parse;

use val::{Val};
use out::{Out};
use p_err::{PErr};
use pr::{PR};
use step::{Step};
use p_ctx::{PCtx};
use std_deferred::{StdDeferred};
use constants::{LOOKAHEAD};
use parse_append::{append, equal_fold, format_error, set_field};
