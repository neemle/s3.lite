//! The document of a version listing with delete markers. The types of s3s list the two kinds of entry apart and give a
//! delete marker no ETag, size or storage class; the original server writes one list in the order of the listing, and all
//! three elements in every marker.
use crate::ctx::Cx;
use crate::list_common::{named, storage_class};
use crate::sure::sure;
use s3lite_types::cmd::ObjectInfo;
use s3s::dto::{DeleteMarkerEntry, ListObjectVersionsOutput, ObjectVersion, TimestampFormat};
use s3s::xml::{SerResult, Serialize, SerializeContent, Serializer};
use std::io::Write;

/// The listing as it is written: what surrounds the entries, then the entries.
struct Listing<'a> {
    around: ListObjectVersionsOutput,
    entries: Vec<Entry<'a>>,
}

enum Entry<'a> {
    Version(&'a ObjectVersion),
    Marker(Marker<'a>),
}

/// A delete marker with what the entry type of s3s has no field for.
struct Marker<'a> {
    shown: &'a DeleteMarkerEntry,
    size: i64,
    storage_class: String,
}

/// The document of the listing `output` shows of `objects`, the entries in the order the object layer listed them.
pub(super) fn write(context: &Cx, output: &ListObjectVersionsOutput, objects: &[ObjectInfo]) -> Vec<u8> {
    let around = ListObjectVersionsOutput { versions: None, delete_markers: None, ..output.clone() };
    // the two lists of the output were made from these objects, each in their order
    let mut versions = output.versions.iter().flatten();
    let mut markers = output.delete_markers.iter().flatten();
    let entries = named(objects)
        .filter_map(|object| {
            if !object.delete_marker {
                return versions.next().map(Entry::Version);
            }
            markers.next().map(|shown| Entry::Marker(Marker { shown, size: object.size, storage_class: storage_class(context, object) }))
        })
        .collect();
    let mut document = Vec::new();
    let mut serializer = Serializer::new(&mut document);
    // the document is written to memory: nothing can fail
    sure(serializer.decl().and_then(|()| Listing { around, entries }.serialize(&mut serializer)));
    document
}

impl Serialize for Listing<'_> {
    fn serialize<W: Write>(&self, s: &mut Serializer<W>) -> SerResult {
        s.content_with_ns("ListVersionsResult", "http://s3.amazonaws.com/doc/2006-03-01/", self)
    }
}

impl SerializeContent for Listing<'_> {
    fn serialize_content<W: Write>(&self, s: &mut Serializer<W>) -> SerResult {
        self.around.serialize_content(s)?;
        for entry in &self.entries {
            match entry {
                Entry::Version(version) => s.content("Version", *version)?,
                Entry::Marker(marker) => s.content("DeleteMarker", marker)?,
            }
        }
        Ok(())
    }
}

impl SerializeContent for Marker<'_> {
    fn serialize_content<W: Write>(&self, s: &mut Serializer<W>) -> SerResult {
        if let Some(is_latest) = &self.shown.is_latest {
            s.content("IsLatest", is_latest)?;
        }
        if let Some(key) = &self.shown.key {
            s.content("Key", key)?;
        }
        if let Some(last_modified) = &self.shown.last_modified {
            s.timestamp("LastModified", last_modified, TimestampFormat::DateTime)?;
        }
        s.content("ETag", "")?;
        if let Some(owner) = &self.shown.owner {
            s.content("Owner", owner)?;
        }
        s.content("Size", &self.size)?;
        s.content("StorageClass", self.storage_class.as_str())?;
        if let Some(version_id) = &self.shown.version_id {
            s.content("VersionId", version_id)?;
        }
        Ok(())
    }
}
