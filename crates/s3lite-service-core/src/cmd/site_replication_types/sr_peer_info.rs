use crate::admin_types;

#[derive(Clone, Debug, Default)]
pub struct SrPeerInfo {
    pub peer_info: admin_types::PeerInfo,
    pub endpoint_url: Option<url::Url>,
}

impl std::ops::Deref for SrPeerInfo {
    type Target = admin_types::PeerInfo;
    fn deref(&self) -> &Self::Target {
        &self.peer_info
    }
}
