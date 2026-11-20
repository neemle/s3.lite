//! The gaps of the listing tests and of the multipart completion tests: the completion of an upload with checksums, with
//! encrypted uploads and with drives that fail; the scan of the open uploads on the drives (identities that disagree,
//! drives that cannot answer); and the listing of objects across one and several pools (listing caches that are
//! unknown, broken or cannot be written; sets that disagree). They run on the beds of the behaviour tests (`tests/it`) and
//! of the consistency tests: a real object layer on temporary drives, a set whose drives can be made to fail one call at a
//! time, and a node of several pools.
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

mod complete_checksums;
mod complete_faults;
mod complete_sealed;
mod listing_args;
mod listing_caches;
mod listing_groups;
mod listing_sets;
mod parts;
mod scan;
