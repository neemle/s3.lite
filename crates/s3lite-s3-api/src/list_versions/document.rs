//! The document of a version listing with delete markers or a version with no ETag. The types of s3s list the two
//! kinds of entry apart, give a delete marker no ETag, size or storage class, leave out an ETag with no value and write
//! their elements by name; the original server writes one list in the order of the listing, all three elements in every
//! marker, and every element in the order of its own structures.
use crate::ctx::Cx;
use crate::list_common::{named, storage_class};
use crate::sure::sure;
use s3lite_types::cmd::ObjectInfo;
use s3s::dto::{DeleteMarkerEntry, ListObjectVersionsOutput, ObjectVersion, Owner, Timestamp, TimestampFormat};
use s3s::xml::{SerResult, Serialize, SerializeContent, Serializer};
use std::io::Write;

/// The listing as it is written: what surrounds the entries, and the entries between it.
struct Listing<'a> {
    around: &'a ListObjectVersionsOutput,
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

/// The owner of an entry.
struct Holder<'a>(&'a Owner);

/// A version, written in the order of the original.
struct Shown<'a>(&'a ObjectVersion);

/// The document of the listing `output` shows of `objects`, the entries in the order the object layer listed them.
pub(super) fn write(context: &Cx, output: &ListObjectVersionsOutput, objects: &[ObjectInfo]) -> Vec<u8> {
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
    sure(serializer.decl().and_then(|()| Listing { around: output, entries }.serialize(&mut serializer)));
    document
}

impl Serialize for Listing<'_> {
    fn serialize<W: Write>(&self, s: &mut Serializer<W>) -> SerResult {
        s.content_with_ns("ListVersionsResult", "http://s3.amazonaws.com/doc/2006-03-01/", self)
    }
}

/// Writes the element when there is a value for it.
fn put<W: Write, T: SerializeContent + ?Sized>(out: &mut Serializer<W>, name: &str, value: Option<&T>) -> SerResult {
    value.map_or(Ok(()), |value| out.content(name, value))
}

/// Writes `LastModified` when there is an instant for it.
fn put_instant<W: Write>(out: &mut Serializer<W>, value: Option<&Timestamp>) -> SerResult {
    value.map_or(Ok(()), |value| out.timestamp("LastModified", value, TimestampFormat::DateTime))
}

impl SerializeContent for Listing<'_> {
    fn serialize_content<W: Write>(&self, s: &mut Serializer<W>) -> SerResult {
        let around = self.around;
        put(s, "Name", around.name.as_ref())?;
        put(s, "Prefix", around.prefix.as_ref())?;
        put(s, "KeyMarker", around.key_marker.as_ref())?;
        put(s, "NextKeyMarker", around.next_key_marker.as_ref())?;
        put(s, "NextVersionIdMarker", around.next_version_id_marker.as_ref())?;
        put(s, "VersionIdMarker", around.version_id_marker.as_ref())?;
        put(s, "MaxKeys", around.max_keys.as_ref())?;
        put(s, "Delimiter", around.delimiter.as_ref())?;
        put(s, "IsTruncated", around.is_truncated.as_ref())?;
        s.flattened_list("CommonPrefixes", around.common_prefixes.iter().flatten())?;
        for entry in &self.entries {
            match entry {
                Entry::Version(version) => s.content("Version", &Shown(version))?,
                Entry::Marker(marker) => s.content("DeleteMarker", marker)?,
            }
        }
        put(s, "EncodingType", around.encoding_type.as_ref())
    }
}

impl SerializeContent for Shown<'_> {
    fn serialize_content<W: Write>(&self, s: &mut Serializer<W>) -> SerResult {
        let version = self.0;
        put(s, "Key", version.key.as_ref())?;
        put_instant(s, version.last_modified.as_ref())?;
        match &version.e_tag {
            Some(tag) => s.content("ETag", tag)?,
            None => s.content("ETag", "")?,
        }
        put(s, "Size", version.size.as_ref())?;
        put(s, "Owner", version.owner.as_ref().map(Holder).as_ref())?;
        put(s, "StorageClass", version.storage_class.as_ref())?;
        put(s, "IsLatest", version.is_latest.as_ref())?;
        put(s, "VersionId", version.version_id.as_ref())
    }
}

impl SerializeContent for Marker<'_> {
    fn serialize_content<W: Write>(&self, s: &mut Serializer<W>) -> SerResult {
        put(s, "Key", self.shown.key.as_ref())?;
        put_instant(s, self.shown.last_modified.as_ref())?;
        s.content("ETag", "")?;
        s.content("Size", &self.size)?;
        put(s, "Owner", self.shown.owner.as_ref().map(Holder).as_ref())?;
        s.content("StorageClass", self.storage_class.as_str())?;
        put(s, "IsLatest", self.shown.is_latest.as_ref())?;
        put(s, "VersionId", self.shown.version_id.as_ref())
    }
}

impl SerializeContent for Holder<'_> {
    fn serialize_content<W: Write>(&self, s: &mut Serializer<W>) -> SerResult {
        put(s, "ID", self.0.id.as_ref())?;
        put(s, "DisplayName", self.0.display_name.as_ref())
    }
}

#[cfg(test)]
mod tests;
