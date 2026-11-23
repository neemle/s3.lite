use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::peer_s3_client::local_peer_s3_client::LocalPeerS3Client;
use crate::peer_s3_client::s3_peer_sys::S3PeerSys;

// NewS3PeerSys - creates new S3 peer calls.
pub fn new_s3_peer_sys(endpoints: &EndpointServerPools, deps: &ObjectLayerDeps) -> S3PeerSys {
    S3PeerSys {
        peer_clients: new_peer_s3_clients(endpoints, deps),
        pools_count: endpoints.len(),
        heal: deps.heal,
    }
}

/// `reduce_write_quorum_errs` with the errors a bucket operation tolerates.
pub(super) fn reduce_bucket_errs(ctx: &Ctx, errs: &mut [Option<Error>], quorum: usize) -> Option<Error> {
    reduce_write_quorum_errs(ctx, errs, &bucket_op_ignored_errs(), quorum as i64)
}

// newPeerS3Clients creates new peer clients.
pub fn new_peer_s3_clients(endpoints: &EndpointServerPools, deps: &ObjectLayerDeps) -> Vec<Arc<dyn PeerS3Client>> {
    let nodes = endpoints.get_nodes();
    let mut peers: Vec<Arc<dyn PeerS3Client>> = Vec::with_capacity(nodes.len());
    for node in nodes.iter() {
        let client: Arc<dyn PeerS3Client> = if node.is_local {
            Arc::new(LocalPeerS3Client { node: node.clone(), pools: parking_lot::Mutex::new(Vec::new()), drives: deps.drives.clone(), sys: deps.sys.clone() })
        } else {
            new_peer_s3_client(node.clone(), deps.rpc.clone())
        };
        client.set_pools(node.pools.clone());
        peers.push(client);
    }
    peers
}
