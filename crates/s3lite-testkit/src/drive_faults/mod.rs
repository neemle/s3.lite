//! Drives of a [`TestServer`](crate::services_server::TestServer) that fail on demand: every drive of the object layer is
//! wrapped in a [`FaultyDrive`], which passes each call to the real drive unless a rule of the shared [`DriveFaults`]
//! names the operation and the drive. A rule either refuses the call, or lets the drive apply it and then reports a
//! failure (the answer of a remote drive that was lost), for the next `count` calls after `skip` calls went through.

mod result;
mod op;
mod drive_hook;
mod rule;
mod drive_faults;
mod faulty_drive;

pub use op::Op;
pub use drive_hook::DriveHook;
pub use rule::Rule;
pub use drive_faults::DriveFaults;
pub(crate) use faulty_drive::FaultyDrive;

use result::{Result};
