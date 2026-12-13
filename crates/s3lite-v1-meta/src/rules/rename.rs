use std::collections::HashSet;

use s3lite_stored_model::Entries;

use crate::naming::V1Naming;

pub(super) fn keys(naming: &V1Naming, entries: &mut Entries) {
    let mut taken: HashSet<Vec<u8>> = entries.iter().map(|(key, _)| key.clone()).collect();
    let spelled = entries.iter().enumerate();
    let mut renamed: Vec<(usize, Vec<u8>)> = spelled
        .filter_map(|(at, (key, _))| naming.write_spelling(key).map(|wanted| (at, wanted)))
        .collect();
    renamed.sort_by(|first, second| entries[first.0].0.cmp(&entries[second.0].0));
    for (at, wanted) in renamed {
        if taken.insert(wanted.clone()) {
            entries[at].0 = wanted;
        }
    }
}
