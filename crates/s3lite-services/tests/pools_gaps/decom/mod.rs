//! The decommission of the first pool of a node: what it moves, what it cannot move and how the failures read to an admin.

mod decommission_that;
mod whose_decommission;

pub use decommission_that::drain;

use decommission_that::{after_the_move_of_w, decommission_first_pool};
