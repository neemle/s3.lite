use crate::admin_types;

/// PeerSiteInfo is a wrapper struct around admin_types.PeerSite with extra info on site status
#[derive(Clone, Debug, Default)]
pub struct PeerSiteInfo {
    pub peer_site: admin_types::PeerSite,
    pub self_site: bool, // The reference field `self`
    pub deployment_id: String,
    pub empty: bool,      // true if cluster has no buckets
}

impl std::ops::Deref for PeerSiteInfo {
    type Target = admin_types::PeerSite;
    fn deref(&self) -> &Self::Target {
        &self.peer_site
    }
}
