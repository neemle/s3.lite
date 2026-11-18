//! PORT OF go-src/internal/event/name.go (364 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Name - event type enum.
// Refer http://docs.aws.amazon.com/AmazonS3/latest/dev/NotificationHowTo.html#notification-how-to-event-types-and-destinations
// for most basic values we have since extend this and its not really much applicable other than a reference point.
// "s3:Replication:OperationCompletedReplication" is a s3.lite extension.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(pub i32);

// Values of event Name
// Single event types (does not require expansion)

// ObjectAccessedGet Name = 1 + iota
pub const OBJECT_ACCESSED_GET: Name = Name(1);
pub const OBJECT_ACCESSED_GET_RETENTION: Name = Name(2);
pub const OBJECT_ACCESSED_GET_LEGAL_HOLD: Name = Name(3);
pub const OBJECT_ACCESSED_HEAD: Name = Name(4);
pub const OBJECT_ACCESSED_ATTRIBUTES: Name = Name(5);
pub const OBJECT_CREATED_COMPLETE_MULTIPART_UPLOAD: Name = Name(6);
pub const OBJECT_CREATED_COPY: Name = Name(7);
pub const OBJECT_CREATED_POST: Name = Name(8);
pub const OBJECT_CREATED_PUT: Name = Name(9);
pub const OBJECT_CREATED_PUT_RETENTION: Name = Name(10);
pub const OBJECT_CREATED_PUT_LEGAL_HOLD: Name = Name(11);
pub const OBJECT_CREATED_PUT_TAGGING: Name = Name(12);
pub const OBJECT_CREATED_DELETE_TAGGING: Name = Name(13);
pub const OBJECT_REMOVED_DELETE: Name = Name(14);
pub const OBJECT_REMOVED_DELETE_MARKER_CREATED: Name = Name(15);
pub const OBJECT_REMOVED_DELETE_ALL_VERSIONS: Name = Name(16);
pub const OBJECT_REMOVED_NO_OP: Name = Name(17);
pub const BUCKET_CREATED: Name = Name(18);
pub const BUCKET_REMOVED: Name = Name(19);
pub const OBJECT_REPLICATION_FAILED: Name = Name(20);
pub const OBJECT_REPLICATION_COMPLETE: Name = Name(21);
pub const OBJECT_REPLICATION_MISSED_THRESHOLD: Name = Name(22);
pub const OBJECT_REPLICATION_REPLICATED_AFTER_THRESHOLD: Name = Name(23);
pub const OBJECT_REPLICATION_NOT_TRACKED: Name = Name(24);
pub const OBJECT_RESTORE_POST: Name = Name(25);
pub const OBJECT_RESTORE_COMPLETED: Name = Name(26);
pub const OBJECT_TRANSITION_FAILED: Name = Name(27);
pub const OBJECT_TRANSITION_COMPLETE: Name = Name(28);
pub const OBJECT_MANY_VERSIONS: Name = Name(29);
pub const OBJECT_LARGE_VERSIONS: Name = Name(30);
pub const PREFIX_MANY_FOLDERS: Name = Name(31);
pub const ILM_DEL_MARKER_EXPIRATION_DELETE: Name = Name(32);

pub const OBJECT_SINGLE_TYPES_END: Name = Name(33);
// Start Compound types that require expansion:

pub const OBJECT_ACCESSED_ALL: Name = Name(34);
pub const OBJECT_CREATED_ALL: Name = Name(35);
pub const OBJECT_REMOVED_ALL: Name = Name(36);
pub const OBJECT_REPLICATION_ALL: Name = Name(37);
pub const OBJECT_RESTORE_ALL: Name = Name(38);
pub const OBJECT_TRANSITION_ALL: Name = Name(39);
pub const OBJECT_SCANNER_ALL: Name = Name(40);
pub const EVERYTHING: Name = Name(41);

// The number of single names should not exceed 64.
// This will break masking. Use bit 63 as extension.
const _: u64 = 1u64 << (OBJECT_SINGLE_TYPES_END.0 as u32);

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

// The single event names each abbreviated ("All") event type stands for.
const EXPANSIONS: [(Name, &[Name]); 7] = [
    (
        OBJECT_ACCESSED_ALL,
        &[
            OBJECT_ACCESSED_GET,
            OBJECT_ACCESSED_HEAD,
            OBJECT_ACCESSED_GET_RETENTION,
            OBJECT_ACCESSED_GET_LEGAL_HOLD,
            OBJECT_ACCESSED_ATTRIBUTES,
        ],
    ),
    (
        OBJECT_CREATED_ALL,
        &[
            OBJECT_CREATED_COMPLETE_MULTIPART_UPLOAD,
            OBJECT_CREATED_COPY,
            OBJECT_CREATED_POST,
            OBJECT_CREATED_PUT,
            OBJECT_CREATED_PUT_RETENTION,
            OBJECT_CREATED_PUT_LEGAL_HOLD,
            OBJECT_CREATED_PUT_TAGGING,
            OBJECT_CREATED_DELETE_TAGGING,
        ],
    ),
    (
        OBJECT_REMOVED_ALL,
        &[
            OBJECT_REMOVED_DELETE,
            OBJECT_REMOVED_DELETE_MARKER_CREATED,
            OBJECT_REMOVED_NO_OP,
            OBJECT_REMOVED_DELETE_ALL_VERSIONS,
        ],
    ),
    (
        OBJECT_REPLICATION_ALL,
        &[
            OBJECT_REPLICATION_FAILED,
            OBJECT_REPLICATION_COMPLETE,
            OBJECT_REPLICATION_NOT_TRACKED,
            OBJECT_REPLICATION_MISSED_THRESHOLD,
            OBJECT_REPLICATION_REPLICATED_AFTER_THRESHOLD,
        ],
    ),
    (OBJECT_RESTORE_ALL, &[OBJECT_RESTORE_POST, OBJECT_RESTORE_COMPLETED]),
    (OBJECT_TRANSITION_ALL, &[OBJECT_TRANSITION_FAILED, OBJECT_TRANSITION_COMPLETE]),
    (OBJECT_SCANNER_ALL, &[OBJECT_MANY_VERSIONS, OBJECT_LARGE_VERSIONS, PREFIX_MANY_FOLDERS]),
];

impl Name {
    // Expand - returns expanded values of abbreviated event type.
    pub fn expand(&self) -> Vec<Name> {
        if *self == EVERYTHING {
            return (1..OBJECT_SINGLE_TYPES_END.0).map(Name).collect();
        }
        match EXPANSIONS.iter().find(|(all, _)| all == self) {
            Some((_, names)) => names.to_vec(),
            None => vec![*self],
        }
    }

    // Mask returns the type as mask.
    // Compound "All" types are expanded.
    pub fn mask(&self) -> u64 {
        if self.0 < OBJECT_SINGLE_TYPES_END.0 {
            return 1u64 << (self.0 - 1);
        }
        let mut mask: u64 = 0;
        for n in self.expand() {
            mask |= 1u64 << (n.0 - 1);
        }
        mask
    }

    // String - returns string representation of event type.
    pub fn string(&self) -> String {
        NAME_STRINGS.iter().find(|(name, _)| name == self).map_or_else(String::new, |(_, text)| (*text).to_string())
    }

    // MarshalXML - encodes to XML data.
    // TODO(port): Go takes (*xml.Encoder, xml.StartElement); here returns the encoded element as a string.
    pub fn marshal_xml(&self, start: &str) -> Result<String> {
        Ok(format!("<{0}>{1}</{0}>", start, self.string()))
    }

    // UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the already-decoded element text.
    pub fn unmarshal_xml(&mut self, text: &str) -> Result<()> {
        let event_name = parse_name(text)?;

        *self = event_name;
        Ok(())
    }

    // MarshalJSON - encodes to JSON data.
    pub fn marshal_json(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.string())?)
    }

    // UnmarshalJSON - decodes JSON data.
    pub fn unmarshal_json(&mut self, data: &[u8]) -> Result<()> {
        let text: String = serde_json::from_slice(data)?;

        let event_name = parse_name(&text)?;

        *self = event_name;
        Ok(())
    }
}

// Name is encoded as its string form in both JSON and XML (MarshalJSON/MarshalXML).
impl Serialize for Name {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.string())
    }
}

impl<'de> Deserialize<'de> for Name {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        parse_name(&text).map_err(serde::de::Error::custom)
    }
}

// Event names and their wire (S3) strings; the single source for both directions.
const NAME_STRINGS: [(Name, &str); 38] = [
    (BUCKET_CREATED, "s3:BucketCreated:*"),
    (BUCKET_REMOVED, "s3:BucketRemoved:*"),
    (OBJECT_ACCESSED_ALL, "s3:ObjectAccessed:*"),
    (OBJECT_ACCESSED_GET, "s3:ObjectAccessed:Get"),
    (OBJECT_ACCESSED_GET_RETENTION, "s3:ObjectAccessed:GetRetention"),
    (OBJECT_ACCESSED_GET_LEGAL_HOLD, "s3:ObjectAccessed:GetLegalHold"),
    (OBJECT_ACCESSED_HEAD, "s3:ObjectAccessed:Head"),
    (OBJECT_ACCESSED_ATTRIBUTES, "s3:ObjectAccessed:Attributes"),
    (OBJECT_CREATED_ALL, "s3:ObjectCreated:*"),
    (OBJECT_CREATED_COMPLETE_MULTIPART_UPLOAD, "s3:ObjectCreated:CompleteMultipartUpload"),
    (OBJECT_CREATED_COPY, "s3:ObjectCreated:Copy"),
    (OBJECT_CREATED_POST, "s3:ObjectCreated:Post"),
    (OBJECT_CREATED_PUT, "s3:ObjectCreated:Put"),
    (OBJECT_CREATED_PUT_TAGGING, "s3:ObjectCreated:PutTagging"),
    (OBJECT_CREATED_DELETE_TAGGING, "s3:ObjectCreated:DeleteTagging"),
    (OBJECT_CREATED_PUT_RETENTION, "s3:ObjectCreated:PutRetention"),
    (OBJECT_CREATED_PUT_LEGAL_HOLD, "s3:ObjectCreated:PutLegalHold"),
    (OBJECT_REMOVED_ALL, "s3:ObjectRemoved:*"),
    (OBJECT_REMOVED_DELETE, "s3:ObjectRemoved:Delete"),
    (OBJECT_REMOVED_DELETE_MARKER_CREATED, "s3:ObjectRemoved:DeleteMarkerCreated"),
    (OBJECT_REMOVED_NO_OP, "s3:ObjectRemoved:NoOP"),
    (OBJECT_REMOVED_DELETE_ALL_VERSIONS, "s3:ObjectRemoved:DeleteAllVersions"),
    (ILM_DEL_MARKER_EXPIRATION_DELETE, "s3:LifecycleDelMarkerExpiration:Delete"),
    (OBJECT_REPLICATION_ALL, "s3:Replication:*"),
    (OBJECT_REPLICATION_FAILED, "s3:Replication:OperationFailedReplication"),
    (OBJECT_REPLICATION_COMPLETE, "s3:Replication:OperationCompletedReplication"),
    (OBJECT_REPLICATION_NOT_TRACKED, "s3:Replication:OperationNotTracked"),
    (OBJECT_REPLICATION_MISSED_THRESHOLD, "s3:Replication:OperationMissedThreshold"),
    (OBJECT_REPLICATION_REPLICATED_AFTER_THRESHOLD, "s3:Replication:OperationReplicatedAfterThreshold"),
    (OBJECT_RESTORE_ALL, "s3:ObjectRestore:*"),
    (OBJECT_RESTORE_POST, "s3:ObjectRestore:Post"),
    (OBJECT_RESTORE_COMPLETED, "s3:ObjectRestore:Completed"),
    (OBJECT_TRANSITION_ALL, "s3:ObjectTransition:*"),
    (OBJECT_TRANSITION_FAILED, "s3:ObjectTransition:Failed"),
    (OBJECT_TRANSITION_COMPLETE, "s3:ObjectTransition:Complete"),
    (OBJECT_MANY_VERSIONS, "s3:Scanner:ManyVersions"),
    (OBJECT_LARGE_VERSIONS, "s3:Scanner:LargeVersions"),
    (PREFIX_MANY_FOLDERS, "s3:Scanner:BigPrefix"),
];

// ParseName - parses string to Name.
pub fn parse_name(name_text: &str) -> Result<Name> {
    match NAME_STRINGS.iter().find(|(_, text)| *text == name_text) {
        Some((name, _)) => Ok(*name),
        None => Err(ErrInvalidEventName { name: name_text.to_string() }.into()),
    }
}

impl crate::internal::pubsub::Maskable for Name {
    fn mask(&self) -> u64 {
        Name::mask(self)
    }
}
