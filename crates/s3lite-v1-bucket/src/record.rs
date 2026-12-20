use s3lite_time::Timestamp;

/// One of the configuration documents a bucket record holds. The variants are in the order the documents are written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Document {
    Policy,
    Notification,
    Lifecycle,
    ObjectLock,
    Versioning,
    Encryption,
    Tagging,
    Quota,
    Replication,
    Targets,
    TargetsMeta,
    Cors,
}

/// The order the change times are written in; it is not the order of the documents.
pub(crate) const STAMP_ORDER: [Document; 12] = [
    Document::Policy,
    Document::ObjectLock,
    Document::Encryption,
    Document::Tagging,
    Document::Quota,
    Document::Replication,
    Document::Versioning,
    Document::Lifecycle,
    Document::Notification,
    Document::Targets,
    Document::TargetsMeta,
    Document::Cors,
];

impl Document {
    /// Every document, in the order they are written in.
    pub const ALL: [Document; 12] = [
        Document::Policy,
        Document::Notification,
        Document::Lifecycle,
        Document::ObjectLock,
        Document::Versioning,
        Document::Encryption,
        Document::Tagging,
        Document::Quota,
        Document::Replication,
        Document::Targets,
        Document::TargetsMeta,
        Document::Cors,
    ];

    fn slot(self) -> usize {
        self as usize
    }

    /// The key the document is written under.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Document::Policy => "PolicyConfigJSON",
            Document::Notification => "NotificationConfigXML",
            Document::Lifecycle => "LifecycleConfigXML",
            Document::ObjectLock => "ObjectLockConfigXML",
            Document::Versioning => "VersioningConfigXML",
            Document::Encryption => "EncryptionConfigXML",
            Document::Tagging => "TaggingConfigXML",
            Document::Quota => "QuotaConfigJSON",
            Document::Replication => "ReplicationConfigXML",
            Document::Targets => "BucketTargetsConfigJSON",
            Document::TargetsMeta => "BucketTargetsConfigMetaJSON",
            Document::Cors => "CorsConfigXML",
        }
    }

    /// The key the time the document was last changed is written under.
    pub(crate) fn stamp_key(self) -> &'static str {
        match self {
            Document::Policy => "PolicyConfigUpdatedAt",
            Document::Notification => "NotificationConfigUpdatedAt",
            Document::Lifecycle => "LifecycleConfigUpdatedAt",
            Document::ObjectLock => "ObjectLockConfigUpdatedAt",
            Document::Versioning => "VersioningConfigUpdatedAt",
            Document::Encryption => "EncryptionConfigUpdatedAt",
            Document::Tagging => "TaggingConfigUpdatedAt",
            Document::Quota => "QuotaConfigUpdatedAt",
            Document::Replication => "ReplicationConfigUpdatedAt",
            Document::Targets => "BucketTargetsConfigUpdatedAt",
            Document::TargetsMeta => "BucketTargetsConfigMetaUpdatedAt",
            Document::Cors => "CorsConfigUpdatedAt",
        }
    }
}

/// What a bucket metadata file holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BucketRecord {
    pub name: String,
    pub created: Timestamp,
    /// The flag object locking was recorded with before it became a document of its own.
    pub legacy_lock: bool,
    documents: [Vec<u8>; 12],
    stamps: [Timestamp; 12],
}

impl BucketRecord {
    /// A record with no name, no documents and no times.
    pub fn empty() -> BucketRecord {
        BucketRecord {
            name: String::new(),
            created: Timestamp::zero(),
            legacy_lock: false,
            documents: Default::default(),
            stamps: [Timestamp::zero(); 12],
        }
    }

    pub fn document(&self, document: Document) -> &[u8] {
        &self.documents[document.slot()]
    }

    pub fn set_document(&mut self, document: Document, bytes: Vec<u8>) {
        self.documents[document.slot()] = bytes;
    }

    /// When the document was last changed.
    pub fn stamp(&self, document: Document) -> Timestamp {
        self.stamps[document.slot()]
    }

    pub fn set_stamp(&mut self, document: Document, stamp: Timestamp) {
        self.stamps[document.slot()] = stamp;
    }
}
