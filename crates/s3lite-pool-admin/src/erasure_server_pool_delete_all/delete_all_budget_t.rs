use crate::prelude::*;

// Go stdlib errors: Is, As


// An expiry of all versions of a key (ExpiredObjectAllVersions,
// DelMarkerExpiration, a batch expiry that keeps no versions) removes the
// versions of that key and nothing else. On the drives, object a/b lives
// inside the directory of object a, next to the metadata and data of a. The
// purge therefore never deletes that directory: it deletes the versions of
// the key one by one, by version ID, with the version delete of the drives,
// which removes the directory only once it is empty.
//
// It decides and deletes under the object lock that DeleteObject holds, on
// the authoritative history of the key in all pools (objectVersions):
//   - an ILM expiry needs the latest version to expire with all versions as
//     the scanner evaluates it on all of them (lifecycleEventsAllPools); a
//     batch expiry needs the version it matched to be the latest still;
//   - it deletes exactly the versions it approved, with every copy of them
//     in every pool and the older writes of their IDs, and nothing else;
//   - before it deletes anything it reads every drive of every set that
//     holds a copy, and refuses the whole key when a drive cannot be read or
//     when any revision of an approved version there is transitioned or,
//     when the bucket has Object Lock, protected by retention or a legal
//     hold. It deletes on exactly the drives it read;
//   - a batch expiry then authorizes every copy of every approved version,
//     and every revision of one that a drive holds, for the submitter of the
//     job, and the purge deletes nothing unless all of them are allowed;
//   - it deletes the oldest version first and the latest version last and
//     alone, once every older version is gone from every pool. A purge that
//     stops early keeps the latest version, so it never exposes an older
//     one, and the next expiry continues on a fresh history.

// deleteAllBudget bounds one purge, which holds the object lock while it
// runs. It stops before the next version once it removed versions versions
// or ran for duration, its reads and checks included.
pub struct DeleteAllBudgetT {
    pub versions: usize,
    pub duration: Duration,
}
