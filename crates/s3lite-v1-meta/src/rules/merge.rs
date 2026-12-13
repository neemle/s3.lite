use s3lite_stored_model::{MergeRule, VersionEntry, VersionKind};

use super::rank::Header;

#[derive(Debug, Clone, Copy)]
struct Vote<'lists> {
    entry: &'lists VersionEntry,
    header: Header,
}

struct Tally<'lists> {
    tops: Vec<Vote<'lists>>,
    quorum: usize,
    strict: bool,
}

struct Group<'lists> {
    key: Header,
    size: usize,
    last: Vote<'lists>,
}

fn vote(entry: &VersionEntry) -> Vote<'_> {
    Vote {
        entry,
        header: Header::of(entry),
    }
}

impl<'lists> Tally<'lists> {
    fn groups(&self, reference: &Header, mixed: bool) -> Vec<Group<'lists>> {
        let mut groups: Vec<Group<'lists>> = Vec::new();
        for top in self.tops.iter().filter(|top| top.header.id == reference.id) {
            if !self.strict && !mixed && !top.header.compatible(reference) {
                continue;
            }
            let fingerprint = if self.strict { top.header.fingerprint } else { [0; 4] };
            let key = Header {
                fingerprint,
                ..top.header
            };
            match groups.iter_mut().find(|group| group.key == key) {
                Some(group) => (group.size, group.last) = (group.size + 1, *top),
                None => groups.push(Group {
                    key,
                    size: 1,
                    last: *top,
                }),
            }
        }
        groups
    }

    fn counting(&self, reference: &Header, candidate: Vote<'lists>, mixed: bool) -> (Vote<'lists>, usize) {
        let mut current = (candidate, 0);
        for group in self.groups(reference, mixed) {
            let tie = group.size == current.1 && !wins_tie(&current.0.header, &group.key, mixed);
            if group.size > current.1 || tie {
                current = (group.last, group.size);
            }
        }
        current
    }

    fn step(&self, current: (Vote<'lists>, usize), top: Vote<'lists>) -> (Vote<'lists>, usize) {
        let (candidate, count) = current;
        let loose = !self.strict && top.header.loosely(&candidate.header);
        if top.header == candidate.header {
            (candidate, count + 1)
        } else if top.header.before(&candidate.header) {
            (top, if loose { count + 1 } else { 1 })
        } else if loose {
            (candidate, count + 1)
        } else {
            (candidate, count)
        }
    }

    fn scan(&self) -> (Vote<'lists>, usize) {
        let mut current = (self.tops[0], 1);
        for top in &self.tops[1..] {
            let candidate = current.0.header;
            let apart = top.header != candidate && !top.header.before(&candidate);
            let loose = !self.strict && top.header.loosely(&candidate);
            if apart && !loose && top.header.id == candidate.id {
                return self.counting(&top.header, current.0, false);
            }
            current = self.step(current, *top);
        }
        current
    }

    fn elect(&self, recount: Option<bool>) -> (Vote<'lists>, bool) {
        let (candidate, count) = self.scan();
        if count >= self.quorum {
            return (candidate, true);
        }
        let again = recount.map(|mixed| self.counting(&candidate.header, candidate, mixed));
        match again.filter(|(_, count)| *count >= self.quorum) {
            Some((found, _)) => (found, true),
            None => (candidate, false),
        }
    }
}

fn wins_tie(current: &Header, group: &Header, mixed: bool) -> bool {
    if !mixed {
        return current.before(group);
    }
    let bare = Header {
        fingerprint: [0; 4],
        ..*current
    };
    let wider = (bare.shards.data, bare.shards.parity) > (group.shards.data, group.shards.parity);
    bare.before(group) || (!group.before(&bare) && wider)
}

fn single_null(list: &[VersionEntry]) -> Option<Header> {
    let [entry] = list else { return None };
    let header = Header::of(entry);
    let plain = entry.version.kind() == VersionKind::Object && !header.flags.free_version;
    (plain && header.id == [0; 16]).then_some(header)
}

fn null_recount(lists: &[&[VersionEntry]], strict: bool) -> Option<bool> {
    let filled = lists.iter().filter(|list| !list.is_empty());
    let headers: Option<Vec<Header>> = filled.map(|list| single_null(list)).collect();
    let headers = headers.filter(|headers| !headers.is_empty())?;
    if headers.iter().all(|header| header.shards == headers[0].shards) {
        return Some(false);
    }
    let counted = headers
        .iter()
        .all(|header| header.shards.data > 0 && header.shards.parity > 0);
    (counted && !strict).then_some(true)
}

fn prune(list: &mut &[VersionEntry], chosen: &Header, output: &[VersionEntry]) {
    while let Some((first, rest)) = list.split_first() {
        let header = Header::of(first);
        if header.modified_ns <= chosen.modified_ns && header != *chosen && header.id != chosen.id {
            break;
        }
        *list = rest;
    }
    if list
        .first()
        .is_some_and(|first| output.iter().any(|kept| kept.version.id() == first.version.id()))
    {
        *list = &list[1..];
    }
}

fn complete(output: &[VersionEntry], wanted: usize) -> bool {
    wanted > 0 && output.iter().filter(|entry| !entry.flags.free_version).count() == wanted
}

fn rounds(mut lists: Vec<&[VersionEntry]>, rule: MergeRule) -> Vec<VersionEntry> {
    let strict = rule.strict || rule.quorum <= 1;
    let recount = null_recount(&lists, strict);
    let mut output = Vec::new();
    loop {
        let tops = lists
            .iter()
            .filter_map(|list| list.first())
            .map(vote)
            .collect::<Vec<_>>();
        if tops.len() < rule.quorum.max(1) {
            return output;
        }
        let tally = Tally {
            tops,
            quorum: rule.quorum.max(1),
            strict,
        };
        let (chosen, selected) = tally.elect(recount);
        if selected {
            output.push(chosen.entry.clone());
        }
        lists.iter_mut().for_each(|list| prune(list, &chosen.header, &output));
        if complete(&output, rule.wanted) {
            output.extend_from_slice(lists[0]);
            return output;
        }
    }
}

pub(crate) fn merge(lists: &[&[VersionEntry]], rule: MergeRule) -> Vec<VersionEntry> {
    if lists.len() < rule.quorum.max(1) {
        return Vec::new();
    }
    match lists {
        [only] => only.to_vec(),
        _ => rounds(lists.to_vec(), rule),
    }
}
