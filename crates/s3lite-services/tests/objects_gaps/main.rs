//! Gaps of the object layer: what the caller of a put, a delete, a walk of a drive, a read of the cache blocks of a
//! listing, a purge of all versions and a batch expiry observes with healthy and faulty drives. They run on the beds of the
//! behaviour tests (`tests/it`: a set whose drives fail one call at a time) and of the consistency tests (a node of several
//! pools with rules that fail drive operations, run hooks and count calls).
#[allow(dead_code, unused_imports)]
#[path = "../it/drive_set.rs"]
mod drive_set;
#[allow(dead_code, unused_imports)]
#[path = "../consistency/fixture.rs"]
mod fixture;
#[allow(dead_code, unused_imports)]
#[path = "../it/faulty_drive.rs"]
mod faulty_drive;
#[allow(dead_code, unused_imports)]
#[path = "../it/prelude.rs"]
mod prelude;
#[allow(dead_code, unused_imports)]
#[path = "../it/support.rs"]
mod support;
#[allow(dead_code, unused_imports)]
#[path = "../list_gaps/parts.rs"]
mod parts;

mod batch_faults;
mod bed;
mod cache_blocks;
mod delete_lookup;
mod delete_prefix;
mod delete_protection;
mod put_checksums;
mod small_arms;
mod history_drives;
mod put_drives;
mod stream_parts;
mod walk_drive;
mod walk_legacy;
mod refused_calls;
