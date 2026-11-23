//! Guard for the project name: the project is called s3.lite, so the two legacy product names must not appear in the tree
//! (file contents and path names) except inside the compatibility contracts listed in `arch/legacy_names_allowlist.txt`
//! (wire formats, on-disk names, environment variables, licence attribution).
//!
//! The words themselves are assembled from pieces in this file so that it never contains them. Rules, one per line, fields
//! separated by ` ## `: `<ID> ## <path regex> ## <token regex> ## <reason>`. The matches of the token regexes of every rule whose
//! path regex matches the file are removed from a line; if the line still contains one of the words it is a violation.
//! `EXEMPT ## <path regex> ## - ## <reason>` excludes whole files. Ids: K permanent contract, L licence, I infrastructure name
//! owned by the owner, T temporary (the reason carries an `expiry`).
//!
//! Ratchet: while `arch/legacy_names_baseline.json` exists the per-file count of remaining occurrences may only fall
//! (`LEGACY_NAMES_WRITE_BASELINE=1 cargo test --test no_legacy_names` rewrites it downwards). When the file is absent the guard is
//! strict: every remaining occurrence fails.

mod constants;
mod allow_baseline;
mod allowlist_rejects;
mod rule;
mod allow;
mod scan;

use constants::{MAX_FILE_BYTES, SKIP_DIRS};
use allow_baseline::{ignored, load_allow, parse_allow, residual, scan_all, words};
use rule::{Rule};
use allow::{Allow};
use scan::{Scan};
