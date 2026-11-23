//! Healing of objects on real drives: shards and metadata that are missing, damaged or outdated are rebuilt from the others.

mod constants;
mod an_drive;
mod heal_drives;

use constants::{BUCKET};
use an_drive::{body_of, collecting_healer, heal, object_dir, shard_file, states};
