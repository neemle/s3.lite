//! In-process SFTP server tests: the real SSH transport (russh) and the SFTP session (russh-sftp) over an in-memory
//! backend, driven by a russh client that speaks SFTP v3 by hand. Covers password and certificate authentication, the
//! packet level behaviour of the session (handles, statuses, unsupported operations) and aborted uploads.
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use russh::client::{self, Handler};
use russh::keys::ssh_key::{certificate, private::Ed25519Keypair, Certificate, HashAlg, LineEnding, PrivateKey};
use s3lite_gateway_ftp::cmd::sftp_session::{self, FileCmd, CmdKind, FileInfo, ReaderAt, SftpBackend, SftpError, WriterAt};
use s3lite_gateway_ftp::pkg::sftp::{self as xsftp, LogType, Logger, Options};
use s3lite_gateway_ftp::pkg::ssh_server::{LoginKey, SessionCreds, SshAuth, SshConfig};
use s3lite_sysio::fsmode::FileMode;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// ---- in-memory backend --------------------------------------------------------------------------------------------

#[derive(Default)]
struct Mem {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    events: Mutex<Vec<String>>,
}

struct Rd(Vec<u8>);

#[async_trait]
impl ReaderAt for Rd {
    async fn read_at(&self, buf: &mut [u8], offset: u64) -> Result<usize> {
        let start = (offset as usize).min(self.0.len());
        let n = buf.len().min(self.0.len() - start);
        buf[..n].copy_from_slice(&self.0[start..start + n]);
        Ok(n)
    }
}

struct Wr {
    mem: Arc<Mem>,
    path: String,
    data: Mutex<Vec<u8>>,
}

impl WriterAt for Wr {
    fn write_at(&self, b: &[u8], offset: u64) -> Result<usize> {
        let mut d = self.data.lock().unwrap();
        let end = offset as usize + b.len();
        if d.len() < end {
            d.resize(end, 0);
        }
        d[offset as usize..end].copy_from_slice(b);
        Ok(b.len())
    }

    fn close(&self) -> Result<()> {
        self.mem.files.lock().unwrap().insert(self.path.clone(), self.data.lock().unwrap().clone());
        self.mem.events.lock().unwrap().push(format!("close {}", self.path));
        Ok(())
    }

    fn transfer_error(&self, err: &anyhow::Error) {
        self.mem.events.lock().unwrap().push(format!("transfer-error {}: {}", self.path, err));
    }
}

fn info(name: &str, size: i64, dir: bool) -> Arc<FileInfo> {
    let mode = if dir { FileMode::DIR } else { FileMode::PERM };
    Arc::new(FileInfo::new(name, size, mode, Default::default(), dir))
}

struct Be(Arc<Mem>);

#[async_trait]
impl SftpBackend for Be {
    async fn file_read(&self, path: &str) -> Result<Arc<dyn ReaderAt>> {
        match self.0.files.lock().unwrap().get(path) {
            Some(d) => Ok(Arc::new(Rd(d.clone()))),
            None => Err(std::io::Error::from(std::io::ErrorKind::NotFound).into()),
        }
    }

    async fn file_write(&self, path: &str) -> Result<Arc<dyn WriterAt>> {
        Ok(Arc::new(Wr { mem: self.0.clone(), path: path.into(), data: Mutex::new(vec![]) }))
    }

    async fn file_cmd(&self, cmd: &FileCmd) -> Result<()> {
        match cmd.kind {
            CmdKind::Remove => self.0.files.lock().unwrap().remove(&cmd.path).map(|_| ()).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into()),
            CmdKind::Mkdir => Ok(()),
            _ => Err(SftpError::unsupported().into()),
        }
    }

    async fn file_list(&self, path: &str) -> Result<Vec<Arc<FileInfo>>> {
        let files = self.0.files.lock().unwrap();
        let prefix = format!("{}/", path.trim_end_matches('/'));
        Ok(files.iter().filter_map(|(k, v)| k.strip_prefix(&prefix).map(|n| info(n, v.len() as i64, false))).collect())
    }

    async fn file_stat(&self, path: &str) -> Result<Arc<FileInfo>> {
        match self.0.files.lock().unwrap().get(path) {
            Some(d) => Ok(info(path, d.len() as i64, false)),
            None => Err(std::io::Error::from(std::io::ErrorKind::NotFound).into()),
        }
    }
}

// ---- server -------------------------------------------------------------------------------------------------------

struct NoLog;

impl Logger for NoLog {
    fn Info(&self, _tag: LogType, _msg: &str) {}
    fn Error(&self, _tag: LogType, _err: &anyhow::Error) {}
}

fn host_key() -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[7u8; 32]))
}

fn ca_key() -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[9u8; 32]))
}

struct TestAuth;

#[async_trait]
impl SshAuth for TestAuth {
    async fn password(&self, user: &str, pass: &[u8]) -> Result<SessionCreds> {
        if user == "alice" && pass == b"secret" {
            return Ok(SessionCreds::default());
        }
        Err(anyhow!("denied"))
    }

    async fn public_key(&self, user: &str, key: LoginKey<'_>) -> Result<SessionCreds> {
        let LoginKey::Cert(cert) = key else {
            return Err(anyhow!("not a certificate"));
        };
        if cert.valid_principals().is_empty() || !cert.valid_principals().iter().any(|p| p == user) {
            return Err(anyhow!("principal"));
        }
        let ca = ca_key().public_key().fingerprint(HashAlg::Sha256);
        cert.validate_at(0, &[ca]).map_err(|e| anyhow!("{e}"))?;
        Ok(SessionCreds::default())
    }
}

struct Server {
    port: i32,
    mem: Arc<Mem>,
    task: tokio::task::JoinHandle<()>,
}

// every test takes its own port out of 20090..20100 (the tests of one binary run in parallel)
fn free_port() -> i32 {
    static NEXT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(20090);
    loop {
        let p = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert!(p < 20100, "no free port left in 20090-20099");
        if std::net::TcpListener::bind(("127.0.0.1", p as u16)).is_ok() {
            return p;
        }
    }
}

async fn start(with_password: bool, with_cert: bool) -> Server {
    let mem = Arc::new(Mem::default());
    let cfg = SshConfig {
        host_keys: vec![host_key()],
        password_auth: with_password,
        auth: (with_password || with_cert).then(|| Arc::new(TestAuth) as Arc<dyn SshAuth>),
        ..Default::default()
    };
    let backend = mem.clone();
    let handle: xsftp::SessionHandler = Arc::new(move |stream, _info| {
        let b: Arc<dyn SftpBackend> = Arc::new(Be(backend.clone()));
        tokio::spawn(async move { sftp_session::serve(stream, b).await });
    });
    let port = free_port();
    let opts = Options {
        Port: port,
        PublicIP: "127.0.0.1".into(),
        Logger: Some(Arc::new(NoLog)),
        SSHConfig: Some(Arc::new(cfg)),
        HandleSFTPSession: Some(handle),
        ..Default::default()
    };
    let server = xsftp::NewServer(opts).unwrap();
    let task = tokio::spawn(async move {
        let _ = server.Listen().await;
    });
    Server { port, mem, task }
}

// ---- client -------------------------------------------------------------------------------------------------------

struct Accept;

impl Handler for Accept {
    type Error = anyhow::Error;
    async fn check_server_key(&mut self, _key: &russh::keys::PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

enum Auth {
    Password(&'static str),
    Cert(&'static str),
}

fn user_key() -> Arc<PrivateKey> {
    Arc::new(PrivateKey::from(Ed25519Keypair::from_seed(&[3u8; 32])))
}

fn user_cert(principal: &str) -> Certificate {
    let mut b = certificate::Builder::new(vec![1u8; 32], user_key().public_key().key_data().clone(), 0, u64::MAX).unwrap();
    b.cert_type(certificate::CertType::User).unwrap();
    b.key_id("test").unwrap();
    b.valid_principal(principal).unwrap();
    b.sign(&ca_key()).unwrap()
}

struct Sftp {
    io: russh::ChannelStream<client::Msg>,
    next: u32,
}

async fn connect(port: i32, user: &str, auth: Auth) -> Result<Option<Sftp>> {
    let mut sess = client::connect(Arc::new(client::Config::default()), ("127.0.0.1", port as u16), Accept).await?;
    let ok = match auth {
        Auth::Password(p) => sess.authenticate_password(user, p).await?.success(),
        Auth::Cert(principal) => sess.authenticate_openssh_cert(user, user_key(), user_cert(principal)).await?.success(),
    };
    if !ok {
        return Ok(None);
    }
    let ch = sess.channel_open_session().await?;
    ch.request_subsystem(true, "sftp").await?;
    let mut s = Sftp { io: ch.into_stream(), next: 0 };
    s.io.write_all(&[0, 0, 0, 5, 1, 0, 0, 0, 3]).await?;
    let (t, _) = s.recv().await?;
    assert_eq!(t, 2, "SSH_FXP_VERSION");
    Ok(Some(s))
}

fn pstr(b: &mut Vec<u8>, s: &[u8]) {
    b.extend_from_slice(&(s.len() as u32).to_be_bytes());
    b.extend_from_slice(s);
}

// a cursor over a response body
struct Cur<'a>(&'a [u8]);

impl<'a> Cur<'a> {
    fn u32(&mut self) -> u32 {
        let v = u32::from_be_bytes(self.0[..4].try_into().unwrap());
        self.0 = &self.0[4..];
        v
    }

    fn bytes(&mut self) -> &'a [u8] {
        let n = self.u32() as usize;
        let (b, rest) = self.0.split_at(n);
        self.0 = rest;
        b
    }

    fn string(&mut self) -> String {
        String::from_utf8_lossy(self.bytes()).into_owned()
    }
}

impl Sftp {
    async fn recv(&mut self) -> Result<(u8, Vec<u8>)> {
        let mut l = [0u8; 4];
        self.io.read_exact(&mut l).await?;
        let mut b = vec![0u8; u32::from_be_bytes(l) as usize];
        self.io.read_exact(&mut b).await?;
        let t = b.remove(0);
        Ok((t, b))
    }

    async fn send(&mut self, typ: u8, body: &[u8]) -> Result<u32> {
        self.next += 1;
        let mut p = ((body.len() + 5) as u32).to_be_bytes().to_vec();
        p.push(typ);
        p.extend_from_slice(&self.next.to_be_bytes());
        p.extend_from_slice(body);
        self.io.write_all(&p).await?;
        Ok(self.next)
    }

    // (type, body after the request id) of the response to one request
    async fn call(&mut self, typ: u8, body: &[u8]) -> Result<(u8, Vec<u8>)> {
        let id = self.send(typ, body).await?;
        let (t, b) = self.recv().await?;
        assert_eq!(u32::from_be_bytes(b[..4].try_into().unwrap()), id);
        Ok((t, b[4..].to_vec()))
    }

    async fn status(&mut self, typ: u8, body: &[u8]) -> Result<(u32, String)> {
        let (t, b) = self.call(typ, body).await?;
        assert_eq!(t, 101, "expected a status packet");
        let mut c = Cur(&b);
        Ok((c.u32(), c.string()))
    }

    async fn open(&mut self, path: &str, pflags: u32) -> Result<String> {
        let mut b = Vec::new();
        pstr(&mut b, path.as_bytes());
        b.extend_from_slice(&pflags.to_be_bytes());
        b.extend_from_slice(&0u32.to_be_bytes());
        let (t, r) = self.call(3, &b).await?;
        assert_eq!(t, 102, "expected a handle");
        Ok(Cur(&r).string())
    }

    async fn write_at(&mut self, h: &str, off: u64, data: &[u8]) -> Result<u32> {
        let mut b = Vec::new();
        pstr(&mut b, h.as_bytes());
        b.extend_from_slice(&off.to_be_bytes());
        pstr(&mut b, data);
        Ok(self.status(6, &b).await?.0)
    }

    async fn path_status(&mut self, typ: u8, path: &str, extra: &[u8]) -> Result<(u32, String)> {
        let mut b = Vec::new();
        pstr(&mut b, path.as_bytes());
        b.extend_from_slice(extra);
        self.status(typ, &b).await
    }
}

// ---- tests --------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn password_session_transfers_files_and_reports_statuses() {
    let srv = start(true, false).await;
    assert!(connect(srv.port, "alice", Auth::Password("wrong")).await.unwrap().is_none());
    assert!(connect(srv.port, "mallory", Auth::Password("secret")).await.unwrap().is_none());
    let mut s = connect(srv.port, "alice", Auth::Password("secret")).await.unwrap().expect("password auth");

    // upload (chunks arrive in any order and are put together by offset), then read it back
    let h = s.open("/b/a.txt", 0x1a).await.unwrap();
    assert_eq!(s.write_at(&h, 5, b"world").await.unwrap(), 0);
    assert_eq!(s.write_at(&h, 0, b"hello").await.unwrap(), 0);
    let mut hb = Vec::new();
    pstr(&mut hb, h.as_bytes());
    assert_eq!(s.status(4, &hb).await.unwrap().0, 0);
    assert_eq!(srv.mem.files.lock().unwrap().get("/b/a.txt").unwrap(), b"helloworld");

    let h = s.open("/b/a.txt", 1).await.unwrap();
    let mut rb = Vec::new();
    pstr(&mut rb, h.as_bytes());
    rb.extend_from_slice(&0u64.to_be_bytes());
    rb.extend_from_slice(&100u32.to_be_bytes());
    let (t, r) = s.call(5, &rb).await.unwrap();
    assert_eq!((t, Cur(&r).bytes()), (103, &b"helloworld"[..]));
    rb[h.len() + 4..h.len() + 12].copy_from_slice(&10u64.to_be_bytes());
    let (t, r) = s.call(5, &rb).await.unwrap();
    assert_eq!(t, 101);
    let mut c = Cur(&r);
    assert_eq!((c.u32(), c.string()), (1, "EOF".to_string()));

    // statuses: missing file -> no such file, unsupported operations, unknown handle
    assert_eq!(s.path_status(13, "/b/none", &[]).await.unwrap().0, 2);
    let mut rn = Vec::new();
    pstr(&mut rn, b"/b/other");
    assert_eq!(s.path_status(18, "/b/a.txt", &rn).await.unwrap(), (8, "operation unsupported".to_string()));
    assert_eq!(s.path_status(9, "/b/a.txt", &0u32.to_be_bytes()).await.unwrap().0, 8);
    let mut bad = Vec::new();
    pstr(&mut bad, b"999");
    assert_eq!(s.status(4, &bad).await.unwrap(), (4, "bad file descriptor".to_string()));
    assert_eq!(s.path_status(13, "/b/a.txt", &[]).await.unwrap().0, 0);
    srv.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn certificate_authentication_requires_the_trusted_ca_and_the_principal() {
    let srv = start(false, true).await;
    assert!(connect(srv.port, "alice", Auth::Password("secret")).await.unwrap().is_none(), "no password authentication");
    assert!(connect(srv.port, "alice", Auth::Cert("alice")).await.unwrap().is_some());
    assert!(connect(srv.port, "alice", Auth::Cert("carol")).await.unwrap().is_none(), "principal mismatch");
    srv.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dropped_connection_aborts_the_upload() {
    let srv = start(true, false).await;
    let mut s = connect(srv.port, "alice", Auth::Password("secret")).await.unwrap().unwrap();
    let h = s.open("/b/partial.bin", 0x1a).await.unwrap();
    assert_eq!(s.write_at(&h, 0, b"abc").await.unwrap(), 0);
    drop(s);
    for _ in 0..50 {
        if srv.mem.events.lock().unwrap().iter().any(|e| e.starts_with("transfer-error")) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let ev = srv.mem.events.lock().unwrap().clone();
    assert!(ev.iter().any(|e| e.starts_with("transfer-error /b/partial.bin")), "{:?}", ev);
    srv.task.abort();
}
