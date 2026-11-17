//! The SSH transport of the SFTP gateway: `russh` runs the protocol (key exchange, ciphers, user authentication,
//! channels); this module decides what is accepted. The authentication itself (users, service accounts, LDAP, trusted
//! user CA) is the [`SshAuth`] of the caller, the algorithm lists and host keys come from [`SshConfig`].
//!
//! Only "session" channels that request the `sftp` subsystem are served: every other channel request (`pty-req`,
//! `shell`, `exec`, `env`, `x11-req`, other subsystems) is refused. The key exchange and the authentication have to
//! complete within the handshake deadline.
//!
//! Differences from the Go server, none visible to a client that ends up authenticated or rejected: the public key
//! check runs once the signature was verified (russh asks `auth_publickey_offered` for the probe), and the algorithms
//! russh does not implement (arcfour*, hmac-sha1-96) are dropped from the configured lists.
use crate::prelude::*;
use async_trait::async_trait;
use russh::keys::{Algorithm, Certificate, PrivateKey, PublicKey};
use russh::server::{Auth, Handler, Msg, Session};
use russh::{kex, ChannelId};
use std::borrow::Cow;
use std::net::SocketAddr;
use tokio::sync::oneshot;

/// The S3 credentials an authenticated login carries into the SFTP session.
#[derive(Clone, Debug, Default)]
pub struct SessionCreds {
    pub access_key: String,
    pub secret_key: String,
    pub session_token: String,
}

/// What the session handler learns about the connection it serves.
#[derive(Clone, Debug)]
pub struct SessionInfo {
    pub user: String,
    pub creds: SessionCreds,
    pub remote: SocketAddr,
}

/// The byte stream of the "sftp" subsystem channel.
pub type SessionStream = russh::ChannelStream<Msg>;

/// Invoked for every channel that asked for the `sftp` subsystem after the user authenticated.
pub type SessionHandler = Arc<dyn Fn(SessionStream, SessionInfo) + Send + Sync>;

/// The key a client logs in with: a plain public key or an OpenSSH user certificate.
#[derive(Clone, Copy)]
pub enum LoginKey<'a> {
    Key(&'a PublicKey),
    Cert(&'a Certificate),
}

/// Decides who may log in; an `Ok` carries the S3 credentials of the login.
#[async_trait]
pub trait SshAuth: Send + Sync {
    async fn password(&self, user: &str, pass: &[u8]) -> Result<SessionCreds>;
    async fn public_key(&self, user: &str, key: LoginKey<'_>) -> Result<SessionCreds>;
}

/// The SSH server settings (`ssh.ServerConfig`). An empty algorithm list keeps the default of the transport.
#[derive(Clone, Default)]
pub struct SshConfig {
    pub host_keys: Vec<PrivateKey>,
    pub kex_algos: Vec<String>,
    pub ciphers: Vec<String>,
    pub macs: Vec<String>,
    /// The accepted public key algorithms (Go names, `ssh-ed25519`, `rsa-sha2-256`, ...); empty accepts every algorithm.
    pub pub_key_algos: Vec<String>,
    pub password_auth: bool,
    pub auth: Option<Arc<dyn SshAuth>>,
}

// the algorithm names russh implements out of a Go style list, in the configured order
fn names<T: for<'a> TryFrom<&'a str>>(list: &[String]) -> Vec<T> {
    list.iter().filter_map(|n| T::try_from(n.as_str()).ok()).collect()
}

// the names a client may announce a key of this type under
fn client_key_algos(key: &PublicKey) -> Vec<&'static str> {
    match key.algorithm() {
        Algorithm::Ed25519 => vec!["ssh-ed25519"],
        Algorithm::Ecdsa { curve } => vec![match curve.as_str() {
            "nistp256" => "ecdsa-sha2-nistp256",
            "nistp384" => "ecdsa-sha2-nistp384",
            _ => "ecdsa-sha2-nistp521",
        }],
        Algorithm::Rsa { .. } => vec!["ssh-rsa", "rsa-sha2-256", "rsa-sha2-512"],
        Algorithm::SkEd25519 => vec!["sk-ssh-ed25519@openssh.com"],
        Algorithm::SkEcdsaSha2NistP256 => vec!["sk-ecdsa-sha2-nistp256@openssh.com"],
        _ => vec![],
    }
}

impl SshConfig {
    fn algo_allowed(&self, key: &PublicKey) -> bool {
        self.pub_key_algos.is_empty() || client_key_algos(key).iter().any(|a| self.pub_key_algos.iter().any(|b| b == a))
    }

    // the transport settings: host keys, algorithm lists, authentication methods and attempt limit
    fn transport(&self) -> Result<russh::server::Config> {
        if self.host_keys.is_empty() {
            return Err(anyhow!("ssh: server has no host keys"));
        }
        let mut c = russh::server::Config::default();
        c.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-Go"));
        c.keys = self.host_keys.clone();
        self.apply_algorithms(&mut c);
        c.preferred.compression = Cow::Owned(vec![russh::compression::NONE]);
        let mut methods = vec![russh::MethodKind::PublicKey];
        if self.password_auth {
            methods.push(russh::MethodKind::Password);
        }
        c.methods = russh::MethodSet::from(methods.as_slice());
        c.max_auth_attempts = 6;
        c.auth_rejection_time = Duration::from_millis(0);
        c.inactivity_timeout = None;
        c.nodelay = true;
        Ok(c)
    }

    fn apply_algorithms(&self, c: &mut russh::server::Config) {
        let mut kexes: Vec<kex::Name> = names(&self.kex_algos);
        if !kexes.is_empty() {
            kexes.push(kex::EXTENSION_SUPPORT_AS_SERVER);
            kexes.push(kex::EXTENSION_OPENSSH_STRICT_KEX_AS_SERVER);
            c.preferred.kex = Cow::Owned(kexes);
        }
        if !self.ciphers.is_empty() {
            c.preferred.cipher = Cow::Owned(names(&self.ciphers));
        }
        if !self.macs.is_empty() {
            c.preferred.mac = Cow::Owned(names(&self.macs));
        }
    }
}

// the channel of a "session" is parked here until the "sftp" subsystem is requested for it
struct Conn {
    cfg: Arc<SshConfig>,
    user: String,
    remote: SocketAddr,
    creds: Option<SessionCreds>,
    chans: HashMap<ChannelId, russh::Channel<Msg>>,
    handler: SessionHandler,
    authed: Option<oneshot::Sender<()>>,
}

impl Conn {
    // the outcome of an authentication: its credentials make the connection authenticated
    fn verdict(&mut self, res: Result<SessionCreds>) -> Auth {
        match res {
            Ok(c) => {
                self.creds = Some(c);
                Auth::Accept
            }
            Err(_) => Auth::reject(),
        }
    }

    async fn key_auth(&mut self, user: &str, key: LoginKey<'_>) -> Auth {
        self.user = user.to_string();
        let Some(auth) = self.cfg.auth.clone() else {
            return Auth::reject();
        };
        let res = auth.public_key(user, key).await;
        self.verdict(res)
    }
}

impl Handler for Conn {
    type Error = Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth> {
        self.user = user.to_string();
        let Some(auth) = self.cfg.auth.clone().filter(|_| self.cfg.password_auth) else {
            return Ok(Auth::reject());
        };
        let res = auth.password(user, password.as_bytes()).await;
        Ok(self.verdict(res))
    }

    async fn auth_publickey_offered(&mut self, _user: &str, offer: russh::server::PublicKeyOffer<'_>) -> Result<Auth> {
        if self.cfg.auth.is_some() && self.cfg.algo_allowed(offer.public_key) {
            return Ok(Auth::Accept);
        }
        Ok(Auth::reject())
    }

    async fn auth_publickey(&mut self, user: &str, verified: russh::server::VerifiedPublicKey<'_>) -> Result<Auth> {
        let key = verified.public_key;
        if !self.cfg.algo_allowed(key) {
            return Ok(Auth::reject());
        }
        Ok(self.key_auth(user, LoginKey::Key(key)).await)
    }

    async fn auth_openssh_certificate(&mut self, user: &str, cert: &Certificate) -> Result<Auth> {
        Ok(self.key_auth(user, LoginKey::Cert(cert)).await)
    }

    async fn auth_succeeded(&mut self, _session: &mut Session) -> Result<()> {
        if let Some(tx) = self.authed.take() {
            let _ = tx.send(());
        }
        Ok(())
    }

    async fn channel_open_session(
        &mut self,
        channel: russh::Channel<Msg>,
        reply: russh::server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<()> {
        self.chans.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    // only the "sftp" subsystem is answered with success and starts the session handler
    async fn subsystem_request(&mut self, channel: ChannelId, name: &str, session: &mut Session) -> Result<()> {
        let parked = if name == "sftp" { self.chans.remove(&channel) } else { None };
        let Some(ch) = parked else {
            return Ok(session.channel_failure(channel)?);
        };
        session.channel_success(channel)?;
        let info = SessionInfo { user: self.user.clone(), creds: self.creds.clone().unwrap_or_default(), remote: self.remote };
        (self.handler)(ch.into_stream(), info);
        Ok(())
    }

    // "pty-req", "shell", "exec", "env" and "x11-req" are all rejected
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _t: &str,
        _c: u32,
        _r: u32,
        _pw: u32,
        _ph: u32,
        _m: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<()> {
        Ok(session.channel_failure(channel)?)
    }

    async fn x11_request(
        &mut self,
        channel: ChannelId,
        _single: bool,
        _proto: &str,
        _cookie: &str,
        _screen: u32,
        session: &mut Session,
    ) -> Result<()> {
        Ok(session.channel_failure(channel)?)
    }

    async fn env_request(&mut self, channel: ChannelId, _name: &str, _value: &str, session: &mut Session) -> Result<()> {
        Ok(session.channel_failure(channel)?)
    }

    async fn shell_request(&mut self, channel: ChannelId, session: &mut Session) -> Result<()> {
        Ok(session.channel_failure(channel)?)
    }

    async fn exec_request(&mut self, channel: ChannelId, _cmd: &[u8], session: &mut Session) -> Result<()> {
        Ok(session.channel_failure(channel)?)
    }
}

/// Runs the SSH server side of one accepted connection until it ends; the key exchange and the authentication have to
/// complete within `deadline` (the connection is dropped otherwise), the session itself is not limited.
pub async fn serve_connection(
    stream: tokio::net::TcpStream,
    remote: SocketAddr,
    cfg: Arc<SshConfig>,
    deadline: Duration,
    handler: SessionHandler,
) -> Result<()> {
    let _ = stream.set_nodelay(true);
    let transport = Arc::new(cfg.transport()?);
    let (tx, rx) = oneshot::channel();
    let conn = Conn { cfg, user: String::new(), remote, creds: None, chans: HashMap::new(), handler, authed: Some(tx) };
    let started = tokio::time::Instant::now();
    let session = tokio::time::timeout(deadline, russh::server::run_stream(transport, stream, conn))
        .await
        .map_err(|_| anyhow!("ssh: handshake failed: i/o timeout"))??;
    let handle = session.handle();
    tokio::pin!(session);
    wait_authenticated(&mut session, handle, rx, started + deadline).await?;
    // once authenticated, how the session ends is not a handshake failure
    let _ = session.await;
    Ok(())
}

// waits until the user is authenticated; the connection is dropped when it ends first or the deadline passes
async fn wait_authenticated(
    session: &mut std::pin::Pin<&mut russh::server::RunningSession<Conn>>,
    handle: russh::server::Handle,
    authenticated: oneshot::Receiver<()>,
    until: tokio::time::Instant,
) -> Result<()> {
    tokio::select! {
        _ = authenticated => Ok(()),
        r = &mut *session => r.map_err(Error::from).and_then(|_| Err(anyhow!("ssh: handshake failed: EOF"))),
        _ = tokio::time::sleep_until(until) => {
            let reason = russh::Disconnect::ByApplication;
            let _ = handle.disconnect(reason, "handshake timeout".to_string(), String::new()).await;
            Err(anyhow!("ssh: handshake failed: i/o timeout"))
        }
    }
}
