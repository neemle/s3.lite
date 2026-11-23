//! Which drives hold the newest copy of an object (`list_online_disks`) and what state its parts are in on each of them
//! (`check_object_with_all_parts`), against real shard files that are corrupted, truncated or removed on disk.

mod constants;
mod disks;
mod parts_are;
mod data_parts;
mod stored;
mod inputs;
mod audited;

use constants::{BLOCK, BUCKET, DATA_DIR, OBJECT, SIZE};
use disks::{Disks};
use parts_are::{all, audit, inputs, statuses, stored};
use stored::{Stored};
use inputs::{Inputs};
use audited::{Audited};
