use s3lite_time::Timestamp;
use s3lite_policy::domain::policy;

/// What the creation of a service account is asked to create (also the shape of a replicated snapshot).
#[derive(Debug, Clone, Default)]
pub struct NewServiceAccountOpts {
    pub session_policy: Option<policy::Policy>,
    pub access_key: String,
    pub secret_key: String,
    pub status: String, // Used by replication snapshots; local creates default to enabled.
    pub name: String,
    pub description: String,
    pub expiration: Option<Timestamp>,
    pub allow_site_replicator_account: bool, // allow creating internal service account for site-replication.
    pub preserve_empty_embedded_policy: bool, // preserve historical deny-all empty embedded policies on snapshot import/replication.

    pub claims: serde_json::Map<String, serde_json::Value>,
}
