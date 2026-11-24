//! `format.json` (formatErasureV3): construction, wire shape, writing and loading on real drives, quorum selection,
//! cross-checks between drives, migration of the old versions and hostile files.

mod format_drive;
mod format_drive_migration;
mod version_drive;
mod tracker_host;
mod burning_host;
mod one_drive;

