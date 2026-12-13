use std::collections::HashSet;

use s3lite_stored_model::{Entries, Version};

use crate::naming::V1Naming;

pub(super) fn keys(entries: &mut Entries, spelling: impl Fn(&[u8]) -> Option<Vec<u8>>) {
    let mut taken: HashSet<Vec<u8>> = entries.iter().map(|(key, _)| key.clone()).collect();
    let spelled = entries.iter().enumerate();
    let mut renamed: Vec<(usize, Vec<u8>)> = spelled
        .filter_map(|(at, (key, _))| spelling(key).map(|wanted| (at, wanted)))
        .collect();
    renamed.sort_by(|first, second| entries[first.0].0.cmp(&entries[second.0].0));
    for (at, wanted) in renamed {
        if taken.insert(wanted.clone()) {
            entries[at].0 = wanted;
        }
    }
}

pub(crate) fn decoded(naming: &V1Naming, version: &mut Version) {
    let spelling = |key: &[u8]| naming.read_spelling(key);
    match version {
        Version::Object(object) => {
            object.system.iter_mut().for_each(|entries| keys(entries, spelling));
            object.user.iter_mut().for_each(|entries| keys(entries, spelling));
        }
        Version::DeleteMarker(marker) => marker.system.iter_mut().for_each(|entries| keys(entries, spelling)),
        Version::Legacy(legacy) => keys(&mut legacy.object.meta, spelling),
        Version::Unreadable(_) => {}
    }
}
