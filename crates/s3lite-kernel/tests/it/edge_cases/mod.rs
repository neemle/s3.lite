//! Rules that only show up on unusual input: the contract tests of the other files reach the usual paths, these
//! reach the remaining decisions (one test per rule, named after the rule).

mod an_empty;
mod that_host;
mod write_handle;
mod failing_writer;
mod flaky;

use write_handle::{WriteHandle};
use failing_writer::{FailingWriter};
use flaky::{Flaky};
