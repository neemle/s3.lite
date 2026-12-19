//! The walk of one drive (node 4C section 1): entries ascending by the bytes of their reported names.

use crate::drive::V1Drive;
use crate::errors::{found, from_layout};
use crate::files::Entry;
use crate::paths::check_path;
use crate::records::Form;
use s3lite_stored_model::{DriveError, ObjectFile, StoredEntry, VersionKind, WalkEntry, WalkKind, WalkRequest};
use std::path::{Path, PathBuf};

type Emit<'emit> = dyn FnMut(WalkEntry) -> Result<(), DriveError> + 'emit;

struct Walk<'walk, 'emit> {
    volume: PathBuf,
    request: &'walk WalkRequest,
    emit: &'walk mut Emit<'emit>,
    objects: usize,
}

impl Walk<'_, '_> {
    fn full(&self) -> bool {
        self.request.limit > 0 && self.objects >= self.request.limit
    }

    /// The marker below `above`, which is empty when it lies elsewhere.
    fn below(&self, above: &str) -> &str {
        self.request.forward_to.strip_prefix(above).unwrap_or_default()
    }

    /// A directory is walked when its name, or its name with the slash a prefix is reported with, is not before the
    /// marker: with the marker `a!` the prefix `a/` comes after it, though `a` is before.
    fn wanted(&self, above: &str, first: bool, entry: &Entry) -> bool {
        let filtered = first && !entry.name.starts_with(&self.request.filter_prefix);
        let below = self.below(above);
        let start = below.split('/').next().unwrap_or_default();
        let reached = entry.name.as_str() >= start || format!("{}/", entry.name).as_str() >= below;
        entry.directory && !filtered && reached
    }
}

/// A directory below the one being walked.
struct Child {
    /// The name it is reported under, relative to its directory.
    name: String,
    stored: String,
    kind: WalkKind,
}

/// By reported name; a folder object goes before the prefix of its name.
fn order(child: &Child) -> (&str, bool) {
    (&child.name, child.kind == WalkKind::Prefix)
}

impl V1Drive {
    /// Whether a tree can hold a key: anything but data files in data directories. A file of the oldest form makes a
    /// key only where `oldest` says it may exist.
    fn can_hold_key(&self, directory: &Path, in_data: bool, oldest: bool) -> bool {
        let Ok(entries) = self.files.entries(directory) else {
            return true;
        };
        entries.iter().any(|entry| match self.formats.layout.entry(&entry.name) {
            StoredEntry::Record => true,
            StoredEntry::OldestRecord => oldest,
            kind if entry.directory => {
                let data = matches!(kind, StoredEntry::DataDirectory(_) | StoredEntry::ConvertedData);
                self.can_hold_key(&directory.join(&entry.name), data, oldest)
            }
            kind => !(in_data && kind == StoredEntry::DataFile),
        })
    }

    /// Reports an object unless its record cannot be read.
    fn report(&self, walk: &mut Walk<'_, '_>, directory: &str, name: String, kind: WalkKind) -> Result<(), DriveError> {
        let Some((bytes, form)) = self.raw(&walk.volume, directory)? else {
            return Ok(());
        };
        let journal = self.read_form(&bytes, form, false);
        // an object counts for the limit when what it lists as its latest version is no marker
        let visible = journal.as_ref().is_ok_and(|journal| {
            let latest = journal.versions.iter().find(|entry| !entry.flags.free_version);
            latest.is_some_and(|entry| entry.listed.kind != VersionKind::DeleteMarker)
        });
        walk.objects += usize::from(visible);
        // a record of the oldest form is reported in the current one; text that does not parse is reported as it lies
        let record = match (form, journal) {
            (Form::Current, _) => self.without_data(bytes)?,
            (_, Ok(journal)) => self.encode(&journal)?,
            (_, Err(_)) => bytes,
        };
        (walk.emit)(WalkEntry { name, kind, record })
    }

    fn child(&self, walk: &Walk<'_, '_>, above: &str, stored: String) -> Result<Option<Child>, DriveError> {
        let record = self.file_of(&walk.volume, &format!("{above}{stored}"), ObjectFile::Record)?;
        // a directory that is named like a record is no record: it holds the keys below it
        let is_file = |info: Option<crate::files::Info>| info.filter(|info| !info.directory);
        let mut present = is_file(found(self.files.info(&record))?);
        if present.is_none() && self.first_layout()? {
            let oldest = self.file_of(&walk.volume, &format!("{above}{stored}"), ObjectFile::OldestRecord)?;
            present = is_file(found(self.files.info(&oldest))?);
        }
        if present.is_none() {
            let name = format!("{stored}/");
            let kind = WalkKind::Prefix;
            return Ok(Some(Child { name, stored, kind }));
        }
        let name = self.formats.layout.object_key(&stored);
        let kind = if name.ends_with('/') {
            WalkKind::FolderObject
        } else {
            WalkKind::Object
        };
        Ok(Some(Child { name, stored, kind }))
    }

    fn children(
        &self,
        walk: &Walk<'_, '_>,
        above: &str,
        first: bool,
        entries: Vec<Entry>,
    ) -> Result<Vec<Child>, DriveError> {
        let mut children = Vec::new();
        for entry in entries {
            if walk.wanted(above, first, &entry) {
                children.extend(self.child(walk, above, entry.name)?);
            }
        }
        children.sort_by(|one, other| order(one).cmp(&order(other)));
        Ok(children)
    }

    fn visit(&self, walk: &mut Walk<'_, '_>, above: &str, child: Child) -> Result<(), DriveError> {
        let directory = format!("{above}{}", child.stored);
        let name = format!("{above}{}", child.name);
        if child.kind != WalkKind::Prefix {
            return self.report(walk, &directory, name, child.kind);
        }
        if !self.can_hold_key(&walk.volume.join(&directory), false, self.first_layout()?) {
            return Ok(());
        }
        (walk.emit)(WalkEntry {
            name,
            kind: WalkKind::Prefix,
            record: Vec::new(),
        })?;
        if walk.request.recursive {
            self.walk_directory(walk, &format!("{directory}/"), false)?;
        }
        Ok(())
    }

    /// Walks one directory; `above` is empty or ends in `/`.
    fn walk_directory(&self, walk: &mut Walk<'_, '_>, above: &str, first: bool) -> Result<(), DriveError> {
        let Some(entries) = found(self.files.entries(&walk.volume.join(above)))? else {
            return Ok(());
        };
        let oldest = self.first_layout()?;
        let is_object = entries.iter().any(|entry| !entry.directory && self.is_record(&entry.name, oldest));
        if let Some(directory) = above.strip_suffix('/').filter(|_| is_object) {
            let name = self.formats.layout.object_key(directory);
            return self.report(walk, directory, name, WalkKind::Object);
        }
        for child in self.children(walk, above, first, entries)? {
            if walk.full() {
                break;
            }
            self.visit(walk, above, child)?;
        }
        Ok(())
    }

    /// Whether the name is that of a record; the oldest form counts only where `oldest` says it may exist.
    fn is_record(&self, name: &str, oldest: bool) -> bool {
        match self.formats.layout.entry(name) {
            StoredEntry::Record => true,
            StoredEntry::OldestRecord => oldest,
            _ => false,
        }
    }

    /// The directory to walk, ending in `/` unless it is the volume.
    fn base_of(&self, walk: &mut Walk<'_, '_>) -> Result<String, DriveError> {
        let request = walk.request;
        let base = request.base.as_str();
        let directory = base.strip_suffix('/').unwrap_or(base);
        if directory.is_empty() {
            return Ok(String::new());
        }
        check_path(directory)?;
        if base.ends_with('/') {
            let stored = self.formats.layout.stored_name(base).map_err(from_layout)?;
            self.report(walk, &stored, base.to_string(), WalkKind::FolderObject)?;
        }
        let listed = found(self.files.info(&walk.volume.join(directory)))?;
        if listed.is_none() && request.report_not_found {
            return Err(DriveError::FileNotFound);
        }
        Ok(format!("{directory}/"))
    }

    pub(crate) fn walk_volume(&self, request: &WalkRequest, emit: &mut Emit<'_>) -> Result<(), DriveError> {
        let mut walk = Walk {
            volume: self.volume(&request.volume)?,
            request,
            emit,
            objects: 0,
        };
        let above = self.base_of(&mut walk)?;
        self.walk_directory(&mut walk, &above, true)
    }
}
