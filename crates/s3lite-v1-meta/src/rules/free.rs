use s3lite_stored_model::{DeleteMarker, Entries, Version, VersionId};

use crate::naming::V1Naming;

const REMEMBERED: [&str; 3] = ["transition-tier", "transitioned-object", "transitioned-versionID"];

/// Whether the content of the version is held by a tier, its own copy gone from the drive.
pub(crate) fn transitioned(naming: &V1Naming, replaced: &Version) -> bool {
    let status = naming.exact(replaced.system(), "transition-status");
    status.is_some_and(|(_, status)| status == b"complete")
}

/// The marker that keeps the place of the tiered content of the version: the entries that name it, in the order the
/// version holds them.
pub(crate) fn marker_for(naming: &V1Naming, replaced: &Version, free_id: VersionId) -> DeleteMarker {
    let system = replaced.system();
    let mut found: Vec<usize> = REMEMBERED.iter().filter_map(|name| naming.position(system, name)).collect();
    found.sort_unstable();
    let mut kept: Entries = vec![(naming.key("free-version"), Vec::new())];
    kept.extend(found.into_iter().map(|at| system[at].clone()));
    DeleteMarker {
        id: free_id,
        modified_ns: replaced.modified_ns(),
        system: Some(kept),
    }
}

pub(crate) fn remember(naming: &V1Naming, replaced: &Version, free_id: VersionId) -> Option<Version> {
    transitioned(naming, replaced).then(|| Version::DeleteMarker(marker_for(naming, replaced, free_id)))
}
