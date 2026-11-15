//! PORT OF go-src/internal/event/name.go (364 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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

impl Name {
    // Expand - returns expanded values of abbreviated event type.
    pub fn Expand(&self) -> Vec<Name> {
        match *self {
            ObjectAccessedAll => vec![
                ObjectAccessedGet, ObjectAccessedHead,
                ObjectAccessedGetRetention, ObjectAccessedGetLegalHold, ObjectAccessedAttributes,
            ],
            ObjectCreatedAll => vec![
                ObjectCreatedCompleteMultipartUpload, ObjectCreatedCopy,
                ObjectCreatedPost, ObjectCreatedPut,
                ObjectCreatedPutRetention, ObjectCreatedPutLegalHold,
                ObjectCreatedPutTagging, ObjectCreatedDeleteTagging,
            ],
            ObjectRemovedAll => vec![
                ObjectRemovedDelete,
                ObjectRemovedDeleteMarkerCreated,
                ObjectRemovedNoOP,
                ObjectRemovedDeleteAllVersions,
            ],
            ObjectReplicationAll => vec![
                ObjectReplicationFailed,
                ObjectReplicationComplete,
                ObjectReplicationNotTracked,
                ObjectReplicationMissedThreshold,
                ObjectReplicationReplicatedAfterThreshold,
            ],
            ObjectRestoreAll => vec![
                ObjectRestorePost,
                ObjectRestoreCompleted,
            ],
            ObjectTransitionAll => vec![
                ObjectTransitionFailed,
                ObjectTransitionComplete,
            ],
            ObjectScannerAll => vec![
                ObjectManyVersions,
                ObjectLargeVersions,
                PrefixManyFolders,
            ],
            Everything => {
                let mut res: Vec<Name> = vec![Name(0); (objectSingleTypesEnd.0 - 1) as usize];
                for i in 0..res.len() {
                    res[i] = Name((i + 1) as i32);
                }
                res
            }
            _ => vec![*self],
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
        match *self {
            BucketCreated => return "s3:BucketCreated:*".to_string(),
            BucketRemoved => return "s3:BucketRemoved:*".to_string(),
            ObjectAccessedAll => return "s3:ObjectAccessed:*".to_string(),
            ObjectAccessedGet => return "s3:ObjectAccessed:Get".to_string(),
            ObjectAccessedGetRetention => return "s3:ObjectAccessed:GetRetention".to_string(),
            ObjectAccessedGetLegalHold => return "s3:ObjectAccessed:GetLegalHold".to_string(),
            ObjectAccessedHead => return "s3:ObjectAccessed:Head".to_string(),
            ObjectAccessedAttributes => return "s3:ObjectAccessed:Attributes".to_string(),
            ObjectCreatedAll => return "s3:ObjectCreated:*".to_string(),
            ObjectCreatedCompleteMultipartUpload => return "s3:ObjectCreated:CompleteMultipartUpload".to_string(),
            ObjectCreatedCopy => return "s3:ObjectCreated:Copy".to_string(),
            ObjectCreatedPost => return "s3:ObjectCreated:Post".to_string(),
            ObjectCreatedPut => return "s3:ObjectCreated:Put".to_string(),
            ObjectCreatedPutTagging => return "s3:ObjectCreated:PutTagging".to_string(),
            ObjectCreatedDeleteTagging => return "s3:ObjectCreated:DeleteTagging".to_string(),
            ObjectCreatedPutRetention => return "s3:ObjectCreated:PutRetention".to_string(),
            ObjectCreatedPutLegalHold => return "s3:ObjectCreated:PutLegalHold".to_string(),
            ObjectRemovedAll => return "s3:ObjectRemoved:*".to_string(),
            ObjectRemovedDelete => return "s3:ObjectRemoved:Delete".to_string(),
            ObjectRemovedDeleteMarkerCreated => return "s3:ObjectRemoved:DeleteMarkerCreated".to_string(),
            ObjectRemovedNoOP => return "s3:ObjectRemoved:NoOP".to_string(),
            ObjectRemovedDeleteAllVersions => return "s3:ObjectRemoved:DeleteAllVersions".to_string(),
            ILMDelMarkerExpirationDelete => return "s3:LifecycleDelMarkerExpiration:Delete".to_string(),
            ObjectReplicationAll => return "s3:Replication:*".to_string(),
            ObjectReplicationFailed => return "s3:Replication:OperationFailedReplication".to_string(),
            ObjectReplicationComplete => return "s3:Replication:OperationCompletedReplication".to_string(),
            ObjectReplicationNotTracked => return "s3:Replication:OperationNotTracked".to_string(),
            ObjectReplicationMissedThreshold => return "s3:Replication:OperationMissedThreshold".to_string(),
            ObjectReplicationReplicatedAfterThreshold => return "s3:Replication:OperationReplicatedAfterThreshold".to_string(),
            ObjectRestoreAll => return "s3:ObjectRestore:*".to_string(),
            ObjectRestorePost => return "s3:ObjectRestore:Post".to_string(),
            ObjectRestoreCompleted => return "s3:ObjectRestore:Completed".to_string(),
            ObjectTransitionAll => return "s3:ObjectTransition:*".to_string(),
            ObjectTransitionFailed => return "s3:ObjectTransition:Failed".to_string(),
            ObjectTransitionComplete => return "s3:ObjectTransition:Complete".to_string(),
            ObjectManyVersions => return "s3:Scanner:ManyVersions".to_string(),
            ObjectLargeVersions => return "s3:Scanner:LargeVersions".to_string(),

            PrefixManyFolders => return "s3:Scanner:BigPrefix".to_string(),
            _ => {}
        }

        "".to_string()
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

// ParseName - parses string to Name.
pub fn ParseName(s: &str) -> Result<Name> {
    match s {
        "s3:BucketCreated:*" => Ok(BucketCreated),
        "s3:BucketRemoved:*" => Ok(BucketRemoved),
        "s3:ObjectAccessed:*" => Ok(ObjectAccessedAll),
        "s3:ObjectAccessed:Get" => Ok(ObjectAccessedGet),
        "s3:ObjectAccessed:GetRetention" => Ok(ObjectAccessedGetRetention),
        "s3:ObjectAccessed:GetLegalHold" => Ok(ObjectAccessedGetLegalHold),
        "s3:ObjectAccessed:Head" => Ok(ObjectAccessedHead),
        "s3:ObjectAccessed:Attributes" => Ok(ObjectAccessedAttributes),
        "s3:ObjectCreated:*" => Ok(ObjectCreatedAll),
        "s3:ObjectCreated:CompleteMultipartUpload" => Ok(ObjectCreatedCompleteMultipartUpload),
        "s3:ObjectCreated:Copy" => Ok(ObjectCreatedCopy),
        "s3:ObjectCreated:Post" => Ok(ObjectCreatedPost),
        "s3:ObjectCreated:Put" => Ok(ObjectCreatedPut),
        "s3:ObjectCreated:PutRetention" => Ok(ObjectCreatedPutRetention),
        "s3:ObjectCreated:PutLegalHold" => Ok(ObjectCreatedPutLegalHold),
        "s3:ObjectCreated:PutTagging" => Ok(ObjectCreatedPutTagging),
        "s3:ObjectCreated:DeleteTagging" => Ok(ObjectCreatedDeleteTagging),
        "s3:ObjectRemoved:*" => Ok(ObjectRemovedAll),
        "s3:ObjectRemoved:Delete" => Ok(ObjectRemovedDelete),
        "s3:ObjectRemoved:DeleteMarkerCreated" => Ok(ObjectRemovedDeleteMarkerCreated),
        "s3:ObjectRemoved:NoOP" => Ok(ObjectRemovedNoOP),
        "s3:ObjectRemoved:DeleteAllVersions" => Ok(ObjectRemovedDeleteAllVersions),
        "s3:LifecycleDelMarkerExpiration:Delete" => Ok(ILMDelMarkerExpirationDelete),
        "s3:Replication:*" => Ok(ObjectReplicationAll),
        "s3:Replication:OperationFailedReplication" => Ok(ObjectReplicationFailed),
        "s3:Replication:OperationCompletedReplication" => Ok(ObjectReplicationComplete),
        "s3:Replication:OperationMissedThreshold" => Ok(ObjectReplicationMissedThreshold),
        "s3:Replication:OperationReplicatedAfterThreshold" => Ok(ObjectReplicationReplicatedAfterThreshold),
        "s3:Replication:OperationNotTracked" => Ok(ObjectReplicationNotTracked),
        "s3:ObjectRestore:*" => Ok(ObjectRestoreAll),
        "s3:ObjectRestore:Post" => Ok(ObjectRestorePost),
        "s3:ObjectRestore:Completed" => Ok(ObjectRestoreCompleted),
        "s3:ObjectTransition:Failed" => Ok(ObjectTransitionFailed),
        "s3:ObjectTransition:Complete" => Ok(ObjectTransitionComplete),
        "s3:ObjectTransition:*" => Ok(ObjectTransitionAll),
        "s3:Scanner:ManyVersions" => Ok(ObjectManyVersions),
        "s3:Scanner:LargeVersions" => Ok(ObjectLargeVersions),
        "s3:Scanner:BigPrefix" => Ok(PrefixManyFolders),
        _ => Err(ErrInvalidEventName { Name: s.to_string() }.into()),
    }
}

impl crate::internal::pubsub::Maskable for Name {
    fn Mask(&self) -> u64 {
        Name::Mask(self)
    }
}
