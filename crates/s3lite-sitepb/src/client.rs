//! The client side: a typed client over a channel that signs its calls with the credentials of an account.
use crate::auth::Signed;
use crate::pb::site_client::SiteClient;
use crate::service::MAX_MESSAGE;
use anyhow::{Context as _, anyhow};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use std::future::{Future, ready};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tonic::transport::{Channel, Endpoint};
use tower::Service;

/// A byte stream a channel can run over (a TCP stream, a TLS stream, an in-memory pipe).
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin + 'static {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin + 'static> Stream for T {}

/// The client of the `Site` service of one peer.
pub type Rpc = SiteClient<Signed<Channel>>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Bound of a call that sets no timeout of its own: a peer that went silent must not hold a replication task forever.
const CALL_TIMEOUT: Duration = Duration::from_secs(300);

/// A client of the peer at `host_port` (`site2.example.com:9000`), over TLS when `secure` (with `tls`, which must offer ALPN `h2`
/// or is completed with it) and over plain HTTP/2 (prior knowledge) otherwise. The connection is made with the first call.
pub fn dial(host_port: &str, secure: bool, tls: Option<Arc<rustls::ClientConfig>>, key: &str, secret: &str) -> anyhow::Result<Rpc> {
    let authority: http::uri::Authority = host_port.parse().with_context(|| format!("bad peer address {host_port}"))?;
    let name = ServerName::try_from(authority.host().trim_matches(['[', ']']).to_string()).map_err(|error| anyhow!("bad peer name {host_port}: {error}"))?;
    let tls = match (secure, tls) {
        (true, Some(config)) => Some(TlsConnector::from(with_h2(config))),
        (true, None) => return Err(anyhow!("no TLS configuration for the https peer {host_port}")),
        (false, _) => None,
    };
    let address = format!("{}:{}", authority.host(), authority.port_u16().unwrap_or(if secure { 443 } else { 80 }));
    let connector = dial_connector(address, name, tls, TcpStream::connect, TcpStream::set_nodelay, TlsConnector::connect);
    // the authority parsed above makes a valid URI; the connector ignores it, the server sees it as the host
    let uri = Endpoint::from_shared(format!("http://{host_port}")).expect("a parsed authority is a valid URI");
    typed(tuned(uri).connect_with_connector_lazy(connector), key, secret)
}

/// A client over an already made stream (a test pipe): the channel uses it for its one connection.
pub fn over<IO: Stream>(io: IO, key: &str, secret: &str) -> anyhow::Result<Rpc> {
    let connector = over_connector(io);
    typed(tuned(Endpoint::from_static("http://site.test")).connect_with_connector_lazy(connector), key, secret)
}

fn over_connector<IO: Stream>(io: IO) -> impl Service<http::Uri, Response = TokioIo<IO>, Error = io::Error, Future: Send> + Send {
    let slot = Arc::new(Mutex::new(Some(io)));
    tower::service_fn(move |_: http::Uri| {
        let io = slot.lock().ok().and_then(|mut slot| slot.take());
        ready(io.map(TokioIo::new).ok_or_else(|| io::Error::other("the stream was used already")))
    })
}

fn tuned(endpoint: Endpoint) -> Endpoint {
    endpoint.connect_timeout(CONNECT_TIMEOUT).timeout(CALL_TIMEOUT).tcp_nodelay(true)
}

fn typed(channel: Channel, key: &str, secret: &str) -> anyhow::Result<Rpc> {
    let signed = Signed::new(channel, key, secret).with_context(|| format!("bad account name {key}"))?;
    Ok(SiteClient::new(signed).max_decoding_message_size(MAX_MESSAGE).max_encoding_message_size(MAX_MESSAGE))
}

fn with_h2(config: Arc<rustls::ClientConfig>) -> Arc<rustls::ClientConfig> {
    if config.alpn_protocols.iter().any(|protocol| protocol == b"h2") {
        return config;
    }
    let mut config = (*config).clone();
    config.alpn_protocols = vec![b"h2".to_vec()];
    Arc::new(config)
}

fn dial_connector<IO, Secured, Connecting, Handshaking>(
    address: String,
    name: ServerName<'static>,
    tls: Option<TlsConnector>,
    connect: impl Fn(String) -> Connecting + Clone + Send + 'static,
    set_nodelay: impl Fn(&IO, bool) -> io::Result<()> + Clone + Send + 'static,
    handshake: impl Fn(&TlsConnector, ServerName<'static>, IO) -> Handshaking + Clone + Send + 'static,
) -> impl Service<http::Uri, Response = TokioIo<Box<dyn Stream>>, Error = io::Error, Future: Send> + Send
where
    IO: Stream,
    Secured: Stream,
    Connecting: Future<Output = io::Result<IO>> + Send,
    Handshaking: Future<Output = io::Result<Secured>> + Send,
{
    tower::service_fn(move |_: http::Uri| {
        let (address, name, tls) = (address.clone(), name.clone(), tls.clone());
        let (connect, set_nodelay, handshake) = (connect.clone(), set_nodelay.clone(), handshake.clone());
        async move {
            let tcp = connect(address).await?;
            // Best effort: a broken socket fails the handshake that follows.
            let _ = set_nodelay(&tcp, true);
            let stream: Box<dyn Stream> = match tls {
                Some(tls) => Box::new(handshake(&tls, name, tcp).await?),
                None => Box::new(tcp),
            };
            Ok(TokioIo::new(stream))
        }
    })
}

#[cfg(test)]
mod strict_unit_tests;
