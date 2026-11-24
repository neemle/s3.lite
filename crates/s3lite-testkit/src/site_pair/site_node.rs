use crate::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use s3lite_admin_types::PeerSite;
use s3lite_services::cmd::site_rpc_backend::SiteRpc;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use crate::drive_faults::DriveFaults;
use crate::site_pair::Faults;
use crate::site_pair::faulty_backend::FaultyBackend;
use crate::site_pair::answer_object::accept_peers;
use crate::site_pair::scratch::Scratch;

/// One site: a server of the services layer and the loopback listener its peers call.
pub struct SiteNode {
    pub server: TestServer,
    pub faults: Arc<Faults>,
    pub(super) address: SocketAddr,
    pub(super) scratch: Scratch,
    pub(super) front: Mutex<Option<JoinHandle<()>>>,
}

impl SiteNode {
/// A running site with a listener; the root user of the site is the user of its peers.
    pub async fn start(tag: &str) -> SiteNode {
        SiteNode::over(TestServer::start(tag).await).await
    }

/// A running site whose server configuration has the lines (`identity_ldap server_addr=...`) before its identity providers
    /// initialize.
    pub async fn start_with_config(tag: &str, config_lines: &[String]) -> SiteNode {
        SiteNode::over(TestServer::start_with_config(tag, config_lines).await).await
    }

/// A running site whose drives fail as the returned rules say (none to begin with).
    pub async fn start_faulty(tag: &str) -> (SiteNode, Arc<DriveFaults>) {
        let (server, drives) = TestServer::start_faulty(tag).await;
        (SiteNode::over(server).await, drives)
    }

async fn over(server: TestServer) -> SiteNode {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let node = SiteNode { server, faults: Arc::new(Faults::default()), address, scratch: Scratch::default(), front: Mutex::new(None) };
        node.serve(listener);
        node
    }

fn serve(&self, listener: TcpListener) {
        let app = self.server.app;
        let routes = s3lite_sitepb::routes(FaultyBackend { inner: SiteRpc { host: app.host_ports(), app }, faults: self.faults.clone() });
        let (scratch, faults) = (self.scratch.clone(), self.faults.clone());
        let front = tokio::spawn(accept_peers(listener, routes, app, (scratch, faults)));
        *self.front.lock().unwrap() = Some(front);
    }

/// `http://127.0.0.1:port`: where the peers of this site call it.
    pub fn endpoint(&self) -> String {
        format!("http://{}", self.address)
    }

/// The description of this site in an add request: its name, endpoint and root credentials.
    pub fn peer_site(&self, name: &str) -> PeerSite {
        PeerSite { name: name.to_string(), endpoint: self.endpoint(), access_key: ROOT_ACCESS_KEY.to_string(), secret_key: ROOT_SECRET_KEY.to_string() }
    }

/// The speed tests of this site call the S3 front of the site, as the server calls its own address in production.
    pub fn aim_local_s3_client_here(&self) {
        let app = self.server.app;
        let host_port = self.address.to_string();
        *app.cells.rt.local_node_name.write() = host_port.clone();
        let creds = s3lite_s3client::pkg::credentials::new_static_v4(ROOT_ACCESS_KEY, ROOT_SECRET_KEY, "");
        let client = s3lite_s3client::new(&host_port, s3lite_s3client::Options::<()> { creds, ..Default::default() }).expect("s3 client");
        *app.cells.rt.srv_client.write() = Some(Arc::new(client));
    }

/// The listener goes away with all its connections: the site is down for its peers.
    pub fn go_down(&self) {
        if let Some(front) = self.front.lock().unwrap().take() {
            front.abort();
        }
    }

/// The site listens again on the address it had.
    pub async fn come_up(&self) {
        let listener = TcpListener::bind(self.address).await.expect("rebind");
        self.serve(listener);
    }
}

impl Drop for SiteNode {
    fn drop(&mut self) {
        self.go_down();
    }
}
