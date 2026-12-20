//! Looking files up by a path or a pattern.

use crate::drive::V1Drive;
use crate::errors::found;
use s3lite_stored_model::{DriveError, FileStat, Location};
use std::path::Path;

/// One segment against a pattern of `*`, `?` and `[...]`.
fn matches(pattern: &[char], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|skip| matches(rest, &name[skip..])),
        Some((first, rest)) => name
            .split_first()
            .is_some_and(|(letter, tail)| step(*first, rest, *letter).is_some_and(|left| matches(left, tail))),
    }
}

/// The pattern that remains after its first element has taken a letter.
fn step(first: char, rest: &[char], letter: char) -> Option<&[char]> {
    match first {
        '?' => Some(rest),
        '[' => class(rest, letter),
        same => (same == letter).then_some(rest),
    }
}

fn class(rest: &[char], letter: char) -> Option<&[char]> {
    let end = rest.iter().position(|end| *end == ']')?;
    let negated = rest.first() == Some(&'^') && end > 0;
    let members = &rest[usize::from(negated)..end];
    (!members.is_empty() && member(members, letter) != negated).then(|| &rest[end + 1..])
}

fn member(members: &[char], letter: char) -> bool {
    match members {
        [] => false,
        [low, '-', high, rest @ ..] => (*low..=*high).contains(&letter) || member(rest, letter),
        [one, rest @ ..] => *one == letter || member(rest, letter),
    }
}

fn segment_matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    matches(&pattern, &name)
}

fn joined(above: &str, name: &str) -> String {
    if above.is_empty() {
        return name.to_string();
    }
    format!("{above}/{name}")
}

/// A search of one volume and what it has found.
struct Search<'search> {
    volume: &'search Path,
    found: Vec<FileStat>,
}

impl V1Drive {
    fn stat_one(&self, volume: &Path, name: &str) -> Result<Option<FileStat>, DriveError> {
        let info = found(self.files.info(&volume.join(name)))?;
        Ok(info.map(|info| FileStat {
            name: name.to_string(),
            size: info.length,
            directory: info.directory,
            mode: info.mode,
            modified: info.modified,
        }))
    }

    fn search(&self, search: &mut Search<'_>, above: &str, segments: &[&str]) -> Result<(), DriveError> {
        let Some((first, rest)) = segments.split_first() else {
            search.found.extend(self.stat_one(search.volume, above)?);
            return Ok(());
        };
        let deep = *first == "**";
        if deep {
            self.search(search, above, rest)?;
        }
        let entries = found(self.files.entries(&search.volume.join(above)))?;
        for entry in entries.unwrap_or_default() {
            let below = joined(above, &entry.name);
            if deep && entry.directory {
                self.search(search, &below, segments)?;
            } else if deep && rest.is_empty() {
                // a double star at the end brings in the files of the whole tree
                search.found.extend(self.stat_one(search.volume, &below)?);
            } else if !deep && segment_matches(first, &entry.name) {
                self.search(search, &below, rest)?;
            }
        }
        Ok(())
    }

    pub(crate) fn stat(&self, at: Location<'_>, pattern: bool) -> Result<Vec<FileStat>, DriveError> {
        self.locate(at)?;
        let volume = self.settings.root.join(at.volume);
        let mut search = Search {
            volume: &volume,
            found: Vec::new(),
        };
        if pattern {
            let segments: Vec<&str> = at.path.split('/').collect();
            self.search(&mut search, "", &segments)?;
        } else {
            search.found.extend(self.stat_one(&volume, at.path)?);
        }
        if search.found.is_empty() {
            return Err(DriveError::PathNotFound);
        }
        Ok(search.found)
    }
}
