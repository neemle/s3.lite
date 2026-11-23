//! The xl.meta copies of an object across the drives of a set: which copies agree in quorum, how they are written to and
//! read from real drives (with the revert of a failed write quorum), the shuffles by distribution and the common values
//! of per-drive answers.

mod constants;
mod copies_quorum;
mod signature_most;
mod trio;

use constants::{BUCKET};
use copies_quorum::{positions, trio};
use trio::{Trio};
