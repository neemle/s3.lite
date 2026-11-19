//! A node of the services layer (a real erasure server with every service wired) whose notification system reaches its
//! peers: the peers are managers of a real grid on loopback that answer with canned values, and, for the calls that go over
//! REST, HTTP servers on loopback.
use crate::server::{Setup, TestServer};
use s3lite_grid::internal::grid::{self, RemoteErr, RoundTripper, SingleHandler, TestGrid, setup_test_grid};
use s3lite_kernel::domain::kernel::net::must_parse_host;
use s3lite_rpc_client::RpcClientHost;
use s3lite_services::cmd::{LocalLocker, NotificationSys, new_peer_rest_client};
use s3lite_testkit::http_server::{HttpServer, Req, Resp};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

struct Host(Arc<grid::Manager>);

impl RpcClientHost for Host {
    fn internode_transport(&self) -> Option<Arc<dyn s3lite_services::internal::http::RoundTripper>> {
        Some(s3lite_services::internal::http::DEFAULT_TRANSPORT.clone())
    }

    fn grid(&self) -> Option<Arc<grid::Manager>> {
        Some(self.0.clone())
    }
}

/// What a peer was asked: which peer, by which call, with which values.
#[derive(Clone, Debug)]
pub struct Call {
    pub peer: usize,
    pub handler: &'static str,
    pub values: HashMap<String, String>,
}

/// The values a request of the grid carries, as name and text.
pub trait Values {
    fn values(&self) -> HashMap<String, String>;
}

impl Values for grid::MSS {
    fn values(&self) -> HashMap<String, String> {
        self.0.clone().unwrap_or_default()
    }
}

impl Values for grid::URLValues {
    fn values(&self) -> HashMap<String, String> {
        self.0.clone().unwrap_or_default().into_iter().map(|(name, values)| (name, values.join(","))).collect()
    }
}

/// The REST answers of a peer by the name of the call (`/netperf`), as status and body.
pub type RestAnswers = Arc<Mutex<HashMap<String, (u16, Vec<u8>)>>>;

/// One peer: where its REST calls go and what they answer.
pub struct Peer {
    /// `host:port` the peer is named by (the address of its REST server).
    pub address: String,
    pub rest_answers: RestAnswers,
    pub rest_requests: Arc<Mutex<Vec<Req>>>,
    _rest: HttpServer,
}

pub struct Cluster {
    pub server: TestServer,
    pub peers: Vec<Peer>,
    pub calls: Arc<Mutex<Vec<Call>>>,
    grid: TestGrid,
}

fn rest_peer() -> (Peer, String) {
    let answers: RestAnswers = Arc::new(Mutex::new(HashMap::new()));
    let requests: Arc<Mutex<Vec<Req>>> = Arc::new(Mutex::new(Vec::new()));
    let (served, recorded) = (answers.clone(), requests.clone());
    let rest = HttpServer::start(move |_base, request| {
        recorded.lock().unwrap().push(request.clone());
        let answers = served.lock().unwrap();
        match answers.iter().find(|(method, _)| request.path().ends_with(method.as_str())) {
            Some((_, (status, body))) => Resp { status: *status, headers: vec![], body: body.clone() },
            None => Resp::text(404, "no such call"),
        }
    });
    let address = rest.base().trim_start_matches("http://").to_string();
    (Peer { address: address.clone(), rest_answers: answers, rest_requests: requests, _rest: rest }, address)
}

impl Cluster {
    /// A node with `peer_count` peers; the notification system of the node reaches them.
    pub async fn start(tag: &str, peer_count: usize) -> Cluster {
        Cluster::start_with(tag, peer_count, Setup { pools: 1, ..Default::default() }).await
    }

    pub async fn start_with(tag: &str, peer_count: usize, setup: Setup) -> Cluster {
        let server = TestServer::start_with(tag, setup).await;
        *server.app.infra.lock_server.write() = Some(Arc::new(LocalLocker::new(server.app)));
        let grid = setup_test_grid(peer_count + 1).await.expect("a grid of the node and its peers");
        let host = Arc::new(Host(grid.managers[0].clone()));
        let mut peers = Vec::new();
        let mut clients = Vec::new();
        for (index, grid_host) in grid.hosts.iter().skip(1).enumerate() {
            let (peer, address) = rest_peer();
            let client = new_peer_rest_client(&must_parse_host(&address), grid_host, host.clone());
            let connection = grid.managers[0].connection(grid_host).expect("the connection to the peer");
            connection.wait_for_connect(grid::Ctx::background()).await.unwrap_or_else(|error| panic!("peer {index} answers: {error}"));
            clients.push(Arc::new(client));
            peers.push(peer);
        }
        let all = std::iter::once(None).chain(clients.iter().cloned().map(Some)).collect();
        *server.app.notify.notification_sys.write() = Some(Arc::new(NotificationSys::new(clients, all, server.app)));
        Cluster { server, peers, calls: Arc::new(Mutex::new(Vec::new())), grid }
    }

    /// The notification system of the node.
    pub fn sys(&self) -> Arc<NotificationSys> {
        self.server.app.notify.notification_sys.read().clone().expect("the notification system")
    }

    /// The `address` of every peer, in the order the notification system asks them.
    pub fn addresses(&self) -> Vec<String> {
        self.peers.iter().map(|peer| peer.address.clone()).collect()
    }

    /// Peer `peer` answers `rpc` with what `answer` returns (an error text refuses the call); the call is recorded.
    pub fn answer<Req, Resp>(&self, peer: usize, rpc: &SingleHandler<Req, Resp>, label: &'static str, answer: impl Fn(&Req) -> Result<Resp, String> + Send + Sync + 'static)
    where
        Req: RoundTripper + Values + 'static,
        Resp: RoundTripper + 'static,
    {
        let (calls, new_response) = (self.calls.clone(), rpc.new_resp.clone());
        let handle = move |request: &mut Req| {
            calls.lock().unwrap().push(Call { peer, handler: label, values: request.values() });
            match answer(request) {
                Ok(response) => (response, None),
                Err(message) => (new_response(), Some(RemoteErr(message))),
            }
        };
        rpc.register_handler(&self.grid.managers[peer + 1], Arc::new(handle), &[]).expect("a handler registered once");
    }

    /// Every peer answers `rpc` with what `answer` returns for its index.
    pub fn answer_all<Req, Resp>(&self, rpc: &SingleHandler<Req, Resp>, label: &'static str, answer: impl Fn(usize) -> Result<Resp, String> + Clone + Send + Sync + 'static)
    where
        Req: RoundTripper + Values + 'static,
        Resp: RoundTripper + 'static,
    {
        for peer in 0..self.peers.len() {
            let answer = answer.clone();
            self.answer(peer, rpc, label, move |_| answer(peer));
        }
    }

    /// The recorded calls of `label`, by peer.
    pub fn calls_of(&self, label: &str) -> Vec<Call> {
        let mut calls: Vec<Call> = self.calls.lock().unwrap().iter().filter(|call| call.handler == label).cloned().collect();
        calls.sort_by_key(|call| call.peer);
        calls
    }

    /// Peer `peer` answers the REST call `method` (`/netperf`) with the body.
    pub fn rest_answer(&self, peer: usize, method: &str, status: u16, body: Vec<u8>) {
        self.peers[peer].rest_answers.lock().unwrap().insert(method.to_string(), (status, body));
    }
}
