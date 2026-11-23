use s3lite_urlkit as url;
use std::ops::Deref;
use crate::cmd::endpoint::Endpoint;

// Node holds information about a node in this cluster
#[derive(Clone, Default)]
pub struct Node {
    pub url: url::URL, // embedded *url.URL
    pub pools: Vec<i64>,
    pub is_local: bool,
    pub grid_host: String,
}

impl Deref for Node {
    type Target = url::URL;
    fn deref(&self) -> &url::URL {
        &self.url
    }
}

impl Node {
// fromEndpoint - the node a (remote or local) endpoint belongs to, without any pool recorded yet.
    pub(super) fn from_endpoint(ep: &Endpoint) -> Node {
        Node {
            is_local: ep.is_local,
            url: url::URL {
                scheme: ep.url.scheme.clone(),
                host: ep.url.host.clone(),
                ..Default::default()
            },
            grid_host: ep.grid_host(),
            ..Default::default()
        }
    }
}
