use crate::*;
use const_format::concatcp;

// github.com/google/uuid




// A native restore runs in two phases. It downloads the tier copy of a
// version and erasure-codes it into the tmp volume of the version's set
// without the object lock O, then takes O only to check the version again
// and publish the staged copy drive by drive, as heal does. Hot versions of
// the key stay readable and writable during the download.
//
// The restore lock R of the version tells whether a restore of it runs: a
// POST takes R before O, and the worker that rehydrates the version holds R
// for its whole run. Nothing else takes R, so nothing holds O while it waits
// for R. R is a liveness hint, not an exclusion: a lost refresh can let two
// workers overlap. Only the checks under O decide what is written.

// restoreOwnerPrefix names the restore locks under sysMetaBucket.
pub const RESTORE_OWNER_PREFIX: &str = "restore";

// restoreInlineKey marks a version whose data lives in its xl.meta.
pub const RESTORE_INLINE_KEY: &str = concatcp!(RESERVED_METADATA_PREFIX_LOWER, "inline-data");
