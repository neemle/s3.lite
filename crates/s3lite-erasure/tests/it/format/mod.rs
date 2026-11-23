//! `format.json` (formatErasureV3): construction, wire shape, writing and loading on real drives, quorum selection,
//! cross-checks between drives, migration of the old versions and hostile files.

mod format_drive;
mod format_drive_2;
mod version_drive;
mod tracker_host;
mod burning_host;
mod one_drive;

use format_drive::{some, tmpdir, write_format};
use tracker_host::{TrackerHost};
use burning_host::{BurningHost};
use one_drive::{OneDrive};
