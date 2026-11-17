//! PORT OF go-src/internal/event/name.go (364 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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
pub const ObjectAccessedGet: Name = Name(1);
pub const ObjectAccessedGetRetention: Name = Name(2);
pub const ObjectAccessedGetLegalHold: Name = Name(3);
pub const ObjectAccessedHead: Name = Name(4);
pub const ObjectAccessedAttributes: Name = Name(5);
pub const ObjectCreatedCompleteMultipartUpload: Name = Name(6);
pub const ObjectCreatedCopy: Name = Name(7);
pub const ObjectCreatedPost: Name = Name(8);
pub const ObjectCreatedPut: Name = Name(9);
pub const ObjectCreatedPutRetention: Name = Name(10);
pub const ObjectCreatedPutLegalHold: Name = Name(11);
pub const ObjectCreatedPutTagging: Name = Name(12);
pub const ObjectCreatedDeleteTagging: Name = Name(13);
pub const ObjectRemovedDelete: Name = Name(14);
pub const ObjectRemovedDeleteMarkerCreated: Name = Name(15);
pub const ObjectRemovedDeleteAllVersions: Name = Name(16);
pub const ObjectRemovedNoOP: Name = Name(17);
pub const BucketCreated: Name = Name(18);
pub const BucketRemoved: Name = Name(19);
pub const ObjectReplicationFailed: Name = Name(20);
pub const ObjectReplicationComplete: Name = Name(21);
pub const ObjectReplicationMissedThreshold: Name = Name(22);
pub const ObjectReplicationReplicatedAfterThreshold: Name = Name(23);
pub const ObjectReplicationNotTracked: Name = Name(24);
pub const ObjectRestorePost: Name = Name(25);
pub const ObjectRestoreCompleted: Name = Name(26);
pub const ObjectTransitionFailed: Name = Name(27);
pub const ObjectTransitionComplete: Name = Name(28);
pub const ObjectManyVersions: Name = Name(29);
pub const ObjectLargeVersions: Name = Name(30);
pub const PrefixManyFolders: Name = Name(31);
pub const ILMDelMarkerExpirationDelete: Name = Name(32);

pub const objectSingleTypesEnd: Name = Name(33);
// Start Compound types that require expansion:

pub const ObjectAccessedAll: Name = Name(34);
pub const ObjectCreatedAll: Name = Name(35);
pub const ObjectRemovedAll: Name = Name(36);
pub const ObjectReplicationAll: Name = Name(37);
pub const ObjectRestoreAll: Name = Name(38);
pub const ObjectTransitionAll: Name = Name(39);
pub const ObjectScannerAll: Name = Name(40);
pub const Everything: Name = Name(41);

// The number of single names should not exceed 64.
// This will break masking. Use bit 63 as extension.
const _: u64 = 1u64 << (objectSingleTypesEnd.0 as u32);

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

// The single event names each abbreviated ("All") event type stands for.
const EXPANSIONS: [(Name, &[Name]); 7] = [
    (
        ObjectAccessedAll,
        &[
            ObjectAccessedGet,
            ObjectAccessedHead,
            ObjectAccessedGetRetention,
            ObjectAccessedGetLegalHold,
            ObjectAccessedAttributes,
        ],
    ),
    (
        ObjectCreatedAll,
        &[
            ObjectCreatedCompleteMultipartUpload,
            ObjectCreatedCopy,
            ObjectCreatedPost,
            ObjectCreatedPut,
            ObjectCreatedPutRetention,
            ObjectCreatedPutLegalHold,
            ObjectCreatedPutTagging,
            ObjectCreatedDeleteTagging,
        ],
    ),
    (
        ObjectRemovedAll,
        &[
            ObjectRemovedDelete,
            ObjectRemovedDeleteMarkerCreated,
            ObjectRemovedNoOP,
            ObjectRemovedDeleteAllVersions,
        ],
    ),
    (
        ObjectReplicationAll,
        &[
            ObjectReplicationFailed,
            ObjectReplicationComplete,
            ObjectReplicationNotTracked,
            ObjectReplicationMissedThreshold,
            ObjectReplicationReplicatedAfterThreshold,
        ],
    ),
    (ObjectRestoreAll, &[ObjectRestorePost, ObjectRestoreCompleted]),
    (ObjectTransitionAll, &[ObjectTransitionFailed, ObjectTransitionComplete]),
    (ObjectScannerAll, &[ObjectManyVersions, ObjectLargeVersions, PrefixManyFolders]),
];

impl Name {
    // Expand - returns expanded values of abbreviated event type.
    pub fn Expand(&self) -> Vec<Name> {
        if *self == Everything {
            return (1..objectSingleTypesEnd.0).map(Name).collect();
        }
        match EXPANSIONS.iter().find(|(all, _)| all == self) {
            Some((_, names)) => names.to_vec(),
            None => vec![*self],
        }
    }

    // Mask returns the type as mask.
    // Compound "All" types are expanded.
    pub fn Mask(&self) -> u64 {
        if self.0 < objectSingleTypesEnd.0 {
            return 1u64 << (self.0 - 1);
        }
        let mut mask: u64 = 0;
        for n in self.Expand() {
            mask |= 1u64 << (n.0 - 1);
        }
        mask
    }

    // String - returns string representation of event type.
    pub fn String(&self) -> String {
        NAME_STRINGS.iter().find(|(name, _)| name == self).map_or_else(String::new, |(_, text)| (*text).to_string())
    }

    // MarshalXML - encodes to XML data.
    // TODO(port): Go takes (*xml.Encoder, xml.StartElement); here returns the encoded element as a string.
    pub fn MarshalXML(&self, start: &str) -> Result<String> {
        Ok(format!("<{0}>{1}</{0}>", start, self.String()))
    }

    // UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the already-decoded element text.
    pub fn UnmarshalXML(&mut self, s: &str) -> Result<()> {
        let eventName = ParseName(s)?;

        *self = eventName;
        Ok(())
    }

    // MarshalJSON - encodes to JSON data.
    pub fn MarshalJSON(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.String())?)
    }

    // UnmarshalJSON - decodes JSON data.
    pub fn UnmarshalJSON(&mut self, data: &[u8]) -> Result<()> {
        let s: String = serde_json::from_slice(data)?;

        let eventName = ParseName(&s)?;

        *self = eventName;
        Ok(())
    }
}

// Name is encoded as its string form in both JSON and XML (MarshalJSON/MarshalXML).
impl Serialize for Name {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.String())
    }
}

impl<'de> Deserialize<'de> for Name {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        ParseName(&s).map_err(serde::de::Error::custom)
    }
}

// Event names and their wire (S3) strings; the single source for both directions.
const NAME_STRINGS: [(Name, &str); 38] = [
    (BucketCreated, "s3:BucketCreated:*"),
    (BucketRemoved, "s3:BucketRemoved:*"),
    (ObjectAccessedAll, "s3:ObjectAccessed:*"),
    (ObjectAccessedGet, "s3:ObjectAccessed:Get"),
    (ObjectAccessedGetRetention, "s3:ObjectAccessed:GetRetention"),
    (ObjectAccessedGetLegalHold, "s3:ObjectAccessed:GetLegalHold"),
    (ObjectAccessedHead, "s3:ObjectAccessed:Head"),
    (ObjectAccessedAttributes, "s3:ObjectAccessed:Attributes"),
    (ObjectCreatedAll, "s3:ObjectCreated:*"),
    (ObjectCreatedCompleteMultipartUpload, "s3:ObjectCreated:CompleteMultipartUpload"),
    (ObjectCreatedCopy, "s3:ObjectCreated:Copy"),
    (ObjectCreatedPost, "s3:ObjectCreated:Post"),
    (ObjectCreatedPut, "s3:ObjectCreated:Put"),
    (ObjectCreatedPutTagging, "s3:ObjectCreated:PutTagging"),
    (ObjectCreatedDeleteTagging, "s3:ObjectCreated:DeleteTagging"),
    (ObjectCreatedPutRetention, "s3:ObjectCreated:PutRetention"),
    (ObjectCreatedPutLegalHold, "s3:ObjectCreated:PutLegalHold"),
    (ObjectRemovedAll, "s3:ObjectRemoved:*"),
    (ObjectRemovedDelete, "s3:ObjectRemoved:Delete"),
    (ObjectRemovedDeleteMarkerCreated, "s3:ObjectRemoved:DeleteMarkerCreated"),
    (ObjectRemovedNoOP, "s3:ObjectRemoved:NoOP"),
    (ObjectRemovedDeleteAllVersions, "s3:ObjectRemoved:DeleteAllVersions"),
    (ILMDelMarkerExpirationDelete, "s3:LifecycleDelMarkerExpiration:Delete"),
    (ObjectReplicationAll, "s3:Replication:*"),
    (ObjectReplicationFailed, "s3:Replication:OperationFailedReplication"),
    (ObjectReplicationComplete, "s3:Replication:OperationCompletedReplication"),
    (ObjectReplicationNotTracked, "s3:Replication:OperationNotTracked"),
    (ObjectReplicationMissedThreshold, "s3:Replication:OperationMissedThreshold"),
    (ObjectReplicationReplicatedAfterThreshold, "s3:Replication:OperationReplicatedAfterThreshold"),
    (ObjectRestoreAll, "s3:ObjectRestore:*"),
    (ObjectRestorePost, "s3:ObjectRestore:Post"),
    (ObjectRestoreCompleted, "s3:ObjectRestore:Completed"),
    (ObjectTransitionAll, "s3:ObjectTransition:*"),
    (ObjectTransitionFailed, "s3:ObjectTransition:Failed"),
    (ObjectTransitionComplete, "s3:ObjectTransition:Complete"),
    (ObjectManyVersions, "s3:Scanner:ManyVersions"),
    (ObjectLargeVersions, "s3:Scanner:LargeVersions"),
    (PrefixManyFolders, "s3:Scanner:BigPrefix"),
];

// ParseName - parses string to Name.
pub fn ParseName(s: &str) -> Result<Name> {
    match NAME_STRINGS.iter().find(|(_, text)| *text == s) {
        Some((name, _)) => Ok(*name),
        None => Err(ErrInvalidEventName { Name: s.to_string() }.into()),
    }
}

impl crate::internal::pubsub::Maskable for Name {
    fn Mask(&self) -> u64 {
        Name::Mask(self)
    }
}
