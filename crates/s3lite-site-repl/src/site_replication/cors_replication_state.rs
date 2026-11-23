use base64::Engine;
use s3lite_time::Timestamp;
use crate::site_replication::constants::CORS_REPLICATION_LIVE;
use crate::site_replication::cors_replication_state_kind::CorsReplicationStateKind;

#[derive(Clone, Debug, Default)]
pub struct CorsReplicationState {
    pub kind: CorsReplicationStateKind,
    pub payload: Vec<u8>,
    pub updated_at: Timestamp,
}

impl CorsReplicationState {
pub fn encoded_payload(&self) -> Option<String> {
        if self.kind != CORS_REPLICATION_LIVE {
            return None;
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(&self.payload);
        Some(encoded)
    }
}
