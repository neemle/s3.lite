use s3lite_stored_model::{DeleteMarker, Entries, Version, VersionId};

use crate::naming::V1Naming;

const REMEMBERED: [&str; 3] = ["transition-tier", "transitioned-object", "transitioned-versionID"];

pub(crate) fn remember(naming: &V1Naming, replaced: &Version, free_id: VersionId) -> Option<Version> {
    let system = replaced.system();
    let (_, status) = naming.find(system, "transition-status")?;
    if status != b"complete" {
        return None;
    }
    let mut kept: Entries = vec![(naming.key("free-version"), Vec::new())];
    kept.extend(REMEMBERED.iter().filter_map(|name| naming.find(system, name).cloned()));
    let modified_ns = replaced.modified_ns();
    Some(Version::DeleteMarker(DeleteMarker {
        id: free_id,
        modified_ns,
        system: Some(kept),
    }))
}
