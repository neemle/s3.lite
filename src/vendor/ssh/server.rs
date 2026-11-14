//! The SSH server transport behind `ssh::serve_connection`: russh runs the protocol (key exchange, ciphers, user
//! authentication, channels) while the callbacks, algorithm lists and host keys of `ssh::ServerConfig` decide what it
//! accepts, mirroring golang.org/x/crypto/ssh's NewServerConn plus the channel loop of silo-pkg/sftp.
//!
//! Differences from the Go server, all invisible to a client that ends up authenticated or rejected: the public key
//! callback runs once the signature was verified (russh asks `auth_publickey_offered` for the probe), and the
//! algorithms russh does not implement (arcfour*, hmac-sha1-96) are dropped from the configured lists.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use russh::server::{Auth, Handler, Msg, Session};
use russh::{kex, ChannelId};
use std::borrow::Cow;
use tokio::sync::oneshot;

// the channel of a "session" is parked here until the "sftp" subsystem is requested for it
struct Conn {
    cfg: Arc<ServerConfig>,
    info: ConnInfo,
    perms: Option<Arc<Permissions>>,
    chans: HashMap<ChannelId, russh::Channel<Msg>>,
    handler: SessionHandler,
    authed: Option<oneshot::Sender<()>>,
}

#[derive(Clone)]
struct ConnInfo {
    user: String,
    remote: Addr,
    local: Addr,
}

impl ConnMetadata for ConnInfo {
    fn User(&self) -> String {
        self.user.clone()
    }
    fn SessionID(&self) -> Vec<u8> {
        Vec::new()
    }
    fn ClientVersion(&self) -> Vec<u8> {
        Vec::new()
    }
    fn ServerVersion(&self) -> Vec<u8> {
        b"SSH-2.0-Go".to_vec()
    }
    fn RemoteAddr(&self) -> Addr {
        self.remote.clone()
    }
    fn LocalAddr(&self) -> Addr {
        self.local.clone()
    }
}

// the algorithm names russh implements out of a Go style list, in the configured order
fn names<T: for<'a> TryFrom<&'a str>>(list: &[String]) -> Vec<T> {
    list.iter().filter_map(|n| T::try_from(n.as_str()).ok()).collect()
}

// the host key algorithm a key of this type is announced / accepted under
fn client_key_algos(key: &russh::keys::PublicKey) -> Vec<&'static str> {
    use russh::keys::Algorithm as A;
    match key.algorithm() {
        A::Ed25519 => vec![KeyAlgoED25519],
        A::Ecdsa { curve } => vec![match curve.as_str() {
            "nistp256" => KeyAlgoECDSA256,
            "nistp384" => KeyAlgoECDSA384,
            _ => KeyAlgoECDSA521,
        }],
        A::Rsa { .. } => vec![KeyAlgoRSA, KeyAlgoRSASHA256, KeyAlgoRSASHA512],
        A::SkEd25519 => vec![KeyAlgoSKED25519],
        A::SkEcdsaSha2NistP256 => vec![KeyAlgoSKECDSA256],
        _ => vec![],
    }
}

// ServerConfig.PublicKeyAuthAlgorithms: an empty list allows everything
fn algo_allowed(cfg: &ServerConfig, key: &russh::keys::PublicKey) -> bool {
    cfg.PublicKeyAuthAlgorithms.is_empty()
        || client_key_algos(key)
            .iter()
            .any(|a| cfg.PublicKeyAuthAlgorithms.iter().any(|b| b == a))
}

// the configured algorithm lists (Go's ssh.Config; an empty list keeps the default of the transport)
fn apply_algorithms(c: &mut russh::server::Config, cfg: &ServerConfig) {
    let mut kexes: Vec<kex::Name> = names(&cfg.Config.KeyExchanges);
    if !kexes.is_empty() {
        kexes.push(kex::EXTENSION_SUPPORT_AS_SERVER);
        kexes.push(kex::EXTENSION_OPENSSH_STRICT_KEX_AS_SERVER);
        c.preferred.kex = Cow::Owned(kexes);
    }
    if !cfg.Config.Ciphers.is_empty() {
        c.preferred.cipher = Cow::Owned(names(&cfg.Config.Ciphers));
    }
    if !cfg.Config.MACs.is_empty() {
        c.preferred.mac = Cow::Owned(names(&cfg.Config.MACs));
    }
}

fn build_config(cfg: &ServerConfig) -> Result<russh::server::Config> {
    let keys: Vec<_> = cfg
        .hostKeys
        .iter()
        .filter_map(|k| k.host.as_ref().map(|h| (**h).clone()))
        .collect();
    if keys.is_empty() {
        return Err(anyhow!("ssh: server has no host keys"));
    }
    let mut c = russh::server::Config::default();
    let version = if cfg.ServerVersion.is_empty() {
        "SSH-2.0-Go"
    } else {
        cfg.ServerVersion.as_str()
    };
    c.server_id = russh::SshId::Standard(Cow::Owned(version.to_string()));
    c.keys = keys;
    apply_algorithms(&mut c, cfg);
    apply_auth(&mut c, cfg);
    c.inactivity_timeout = None;
    c.nodelay = true;
    Ok(c)
}

// the authentication methods (publickey always, password unless disabled), the attempt limit and no rejection delay
fn apply_auth(c: &mut russh::server::Config, cfg: &ServerConfig) {
    c.preferred.compression = Cow::Owned(vec![russh::compression::NONE]);
    let mut methods = vec![russh::MethodKind::PublicKey];
    if cfg.PasswordCallback.is_some() {
        methods.push(russh::MethodKind::Password);
    }
    c.methods = russh::MethodSet::from(methods.as_slice());
    c.max_auth_attempts = if cfg.MaxAuthTries > 0 {
        cfg.MaxAuthTries as usize
    } else {
        6
    };
    c.auth_rejection_time = Duration::from_millis(0);
}

impl Conn {
    fn new(cfg: Arc<ServerConfig>, info: ConnInfo, handler: SessionHandler, authed: oneshot::Sender<()>) -> Conn {
        Conn {
            cfg,
            info,
            perms: None,
            chans: HashMap::new(),
            handler,
            authed: Some(authed),
        }
    }

    // the outcome of an authentication callback: its permissions make the connection authenticated
    fn verdict(&mut self, res: Result<Arc<Permissions>>) -> Auth {
        match res {
            Ok(p) => {
                self.perms = Some(p);
                Auth::Accept
            }
            Err(_) => Auth::reject(),
        }
    }

    async fn key_auth(&mut self, user: &str, blob: Result<Vec<u8>>) -> Auth {
        self.info.user = user.to_string();
        let cb = match self.cfg.PublicKeyCallback.clone() {
            Some(cb) => cb,
            None => return Auth::reject(),
        };
        let key = match blob.and_then(|b| ParsePublicKey(&b)) {
            Ok(k) => k,
            Err(e) => return self.verdict(Err(e)),
        };
        let info = self.info.clone();
        let res = cb(&info, key).await;
        self.verdict(res)
    }
}

impl Handler for Conn {
    type Error = Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth> {
        self.info.user = user.to_string();
        let cb = match self.cfg.PasswordCallback.clone() {
            Some(cb) => cb,
            None => return Ok(Auth::reject()),
        };
        let info = self.info.clone();
        let res = cb(&info, password.as_bytes()).await;
        Ok(self.verdict(res))
    }

    async fn auth_publickey_offered(&mut self, _user: &str, key: &russh::keys::PublicKey) -> Result<Auth> {
        if self.cfg.PublicKeyCallback.is_some() && algo_allowed(&self.cfg, key) {
            return Ok(Auth::Accept);
        }
        Ok(Auth::reject())
    }

    async fn auth_publickey(&mut self, user: &str, key: &russh::keys::PublicKey) -> Result<Auth> {
        if !algo_allowed(&self.cfg, key) {
            return Ok(Auth::reject());
        }
        let blob = key.to_bytes().map_err(|e| anyhow!("ssh: {}", e));
        Ok(self.key_auth(user, blob).await)
    }

    async fn auth_openssh_certificate(&mut self, user: &str, cert: &russh::keys::Certificate) -> Result<Auth> {
        let blob = cert.to_bytes().map_err(|e| anyhow!("ssh: {}", e));
        Ok(self.key_auth(user, blob).await)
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
        let parked = if name == "sftp" {
            self.chans.remove(&channel)
        } else {
            None
        };
        let ch = match parked {
            Some(ch) => ch,
            None => return Ok(session.channel_failure(channel)?),
        };
        session.channel_success(channel)?;
        let conn = Arc::new(ServerConn {
            Permissions: self.perms.clone().unwrap_or_default(),
            user: self.info.user.clone(),
            remote: self.info.remote.clone(),
            local: self.info.local.clone(),
        });
        (self.handler)(Channel::new(ch.into_stream()), conn);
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

    async fn env_request(
        &mut self,
        channel: ChannelId,
        _name: &str,
        _value: &str,
        session: &mut Session,
    ) -> Result<()> {
        Ok(session.channel_failure(channel)?)
    }

    async fn shell_request(&mut self, channel: ChannelId, session: &mut Session) -> Result<()> {
        Ok(session.channel_failure(channel)?)
    }

    async fn exec_request(&mut self, channel: ChannelId, _cmd: &[u8], session: &mut Session) -> Result<()> {
        Ok(session.channel_failure(channel)?)
    }
}

/// serve runs the SSH server side of one accepted connection until it ends; the key exchange and the authentication
/// have to complete within `deadline` (the connection is dropped otherwise), the session itself is not limited.
pub(super) async fn serve(
    stream: tokio::net::TcpStream,
    remote: std::net::SocketAddr,
    cfg: Arc<ServerConfig>,
    deadline: Duration,
    handler: SessionHandler,
) -> Result<()> {
    let local = stream.local_addr().map(|a| a.to_string()).unwrap_or_default();
    let _ = stream.set_nodelay(true);
    let rcfg = Arc::new(build_config(&cfg)?);
    let (tx, rx) = oneshot::channel();
    let info = ConnInfo {
        user: String::new(),
        remote: Addr(remote.to_string()),
        local: Addr(local),
    };
    let conn = Conn::new(cfg, info, handler, tx);
    let started = tokio::time::Instant::now();
    let session = tokio::time::timeout(deadline, russh::server::run_stream(rcfg, stream, conn))
        .await
        .map_err(|_| anyhow!("ssh: handshake failed: i/o timeout"))??;
    let handle = session.handle();
    tokio::pin!(session);
    let until = started + deadline;
    wait_authenticated(&mut session, handle, rx, until).await?;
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
        r = &mut *session => r.and_then(|_| Err(anyhow!("ssh: handshake failed: EOF"))),
        _ = tokio::time::sleep_until(until) => {
            let reason = russh::Disconnect::ByApplication;
            let _ = handle.disconnect(reason, "handshake timeout".to_string(), String::new()).await;
            Err(anyhow!("ssh: handshake failed: i/o timeout"))
        }
    }
}
