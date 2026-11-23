use crate::tests::{FaultyObjects, Gateway, Reply, Req, Setup, run};
use futures::future::BoxFuture;
use http::StatusCode;
use std::sync::Arc;

pub(super) const VERSIONING_ON: &str = "<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";

pub(super) const TAGS: &str = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>";

pub(super) const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";

pub(super) const LIFECYCLE: &str = "<LifecycleConfiguration><Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix>a/</Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>";

pub(super) const ENCRYPTION: &str = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";

pub(super) const NOTIFICATION: &str = "<NotificationConfiguration></NotificationConfiguration>";

pub(super) const LOCK: &str = "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>1</Days></DefaultRetention></Rule></ObjectLockConfiguration>";

pub(super) const RETENTION: &str = "<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>";

pub(super) const HOLD: &str = "<LegalHold><Status>ON</Status></LegalHold>";

pub(super) static UPLOADS: std::sync::LazyLock<parking_lot::Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

pub(super) static PARTS: std::sync::LazyLock<parking_lot::Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);
