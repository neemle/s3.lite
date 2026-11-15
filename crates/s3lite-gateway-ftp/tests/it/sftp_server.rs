//! In-process SFTP server tests: the real SSH transport (russh) and the request server over in-memory handlers, driven
//! by a russh client that speaks SFTP v3 by hand. Covers password and certificate authentication, the packet level
//! behaviour of the request server (ordering, handles, unsupported operations) and aborted uploads.
use anyhow::{anyhow, Result};
use russh::client::{self, Handler};
use russh::keys::ssh_key::{certificate, private::Ed25519Keypair, Certificate, LineEnding, PrivateKey};
use s3lite_gateway_ftp::pkg::sftp::{self as xsftp, LogType, Logger, Options};
use s3lite_sysio::fsmode::FileMode;
use s3lite_gostd::vendor::sftp::wire::Cur;
use s3lite_gostd::vendor::sftp::{self, Handlers, Request};
use s3lite_gostd::vendor::ssh::{self, ConnMetadata, Permissions};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// ---- in-memory handlers -------------------------------------------------------------------------------------------

#[derive(Default)]
struct Mem {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    events: Mutex<Vec<String>>,
}

struct Rd(Vec<u8>);

#[async_trait::async_trait]
impl sftp::ReaderAt for Rd {
    async fn ReadAt(&self, buf: &mut [u8], offset: i64) -> Result<usize> {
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

impl sftp::WriterAt for Wr {
    fn WriteAt(&self, b: &[u8], offset: i64) -> Result<usize> {
        let mut d = self.data.lock().unwrap();
        let end = offset as usize + b.len();
        if d.len() < end {
            d.resize(end, 0);
        }
        d[offset as usize..end].copy_from_slice(b);
        Ok(b.len())
    }
    fn Close(&self) -> Result<()> {
        self.mem
            .files
            .lock()
            .unwrap()
            .insert(self.path.clone(), self.data.lock().unwrap().clone());
        self.mem.events.lock().unwrap().push(format!("close {}", self.path));
        Ok(())
    }
    fn TransferError(&self, err: &anyhow::Error) {
        self.mem
            .events
            .lock()
            .unwrap()
            .push(format!("transfer-error {}: {}", self.path, err));
    }
}

struct Entries(Vec<Arc<sftp::FileInfo>>);

impl sftp::ListerAt for Entries {
    fn ListAt(&self, ls: &mut [Arc<sftp::FileInfo>], offset: i64) -> (usize, Option<anyhow::Error>) {
        let off = offset as usize;
        if off >= self.0.len() {
            return (0, Some(sftp::EOF()));
        }
        let n = ls.len().min(self.0.len() - off);
        ls[..n].clone_from_slice(&self.0[off..off + n]);
        (n, if n < ls.len() { Some(sftp::EOF()) } else { None })
    }
}

fn info(name: &str, size: i64, dir: bool) -> Arc<sftp::FileInfo> {
    let mode = if dir { FileMode::DIR } else { FileMode::PERM };
    Arc::new(sftp::FileInfo::new(name, size, mode, Default::default(), dir))
}

#[async_trait::async_trait]
impl sftp::FileReader for Mem {
    async fn Fileread(&self, r: &Request) -> Result<Arc<dyn sftp::ReaderAt>> {
        match self.files.lock().unwrap().get(&r.Filepath) {
            Some(d) => Ok(Arc::new(Rd(d.clone()))),
            None => Err(std::io::Error::from(std::io::ErrorKind::NotFound).into()),
        }
    }
}

struct MemWriter(Arc<Mem>);

#[async_trait::async_trait]
impl sftp::FileWriter for MemWriter {
    async fn Filewrite(&self, r: &Request) -> Result<Arc<dyn sftp::WriterAt>> {
        Ok(Arc::new(Wr {
            mem: self.0.clone(),
            path: r.Filepath.clone(),
            data: Mutex::new(Vec::new()),
        }))
    }
}

#[async_trait::async_trait]
impl sftp::FileCmder for Mem {
    async fn Filecmd(&self, r: &Request) -> Result<()> {
        match r.Method.as_str() {
            "Remove" => self
                .files
                .lock()
                .unwrap()
                .remove(&r.Filepath)
                .map(|_| ())
                .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into()),
            "Mkdir" => Ok(()),
            _ => Err(sftp::ErrSSHFxOpUnsupported.clone().into()),
        }
    }
}

#[async_trait::async_trait]
impl sftp::FileLister for Mem {
    async fn Filelist(&self, r: &Request) -> Result<Box<dyn sftp::ListerAt>> {
        let files = self.files.lock().unwrap();
        if r.Method == "Stat" {
            let found: Vec<_> = files
                .get(&r.Filepath)
                .map(|d| info(&r.Filepath, d.len() as i64, false))
                .into_iter()
                .collect();
            return Ok(Box::new(Entries(found)));
        }
        let prefix = format!("{}/", r.Filepath.trim_end_matches('/'));
        let all = files
            .iter()
            .filter_map(|(k, v)| k.strip_prefix(&prefix).map(|n| info(n, v.len() as i64, false)));
        Ok(Box::new(Entries(all.collect())))
    }
}

// ---- server -------------------------------------------------------------------------------------------------------

struct NoLog;

impl Logger for NoLog {
    fn Info(&self, _tag: LogType, _msg: &str) {}
    fn Error(&self, _tag: LogType, _err: &anyhow::Error) {}
}

fn host_key_pem() -> String {
    let key = PrivateKey::from(Ed25519Keypair::from_seed(&[7u8; 32]));
    key.to_openssh(LineEnding::LF).unwrap().to_string()
}

async fn password_auth(c: &dyn ConnMetadata, pass: &[u8]) -> Result<Arc<Permissions>> {
    if c.User() == "alice" && pass == b"secret" {
        return Ok(Arc::new(Permissions::default()));
    }
    Err(anyhow!("denied"))
}

fn trusted_ca() -> Arc<dyn ssh::PublicKey> {
    let ca = PrivateKey::from(Ed25519Keypair::from_seed(&[9u8; 32]));
    ssh::ParsePublicKey(&ca.public_key().to_bytes().unwrap()).unwrap()
}

async fn cert_auth(c: &dyn ConnMetadata, key: Arc<dyn ssh::PublicKey>) -> Result<Arc<Permissions>> {
    let ca = trusted_ca();
    let cert = key.as_certificate().ok_or_else(|| anyhow!("not a certificate"))?;
    if cert.ValidPrincipals.is_empty() {
        return Err(anyhow!("no principals"));
    }
    let mut checker = ssh::CertChecker::default();
    checker.IsUserAuthority = Some(Arc::new(move |k: &dyn ssh::PublicKey| k.Marshal() == ca.Marshal()));
    checker.Authenticate(c, key.as_ref())?;
    Ok(Arc::new(Permissions::default()))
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
    let handlers = Handlers {
        FileGet: mem.clone(),
        FilePut: Arc::new(MemWriter(mem.clone())),
        FileCmd: mem.clone(),
        FileList: mem.clone(),
    };
    let mut cfg = ssh::ServerConfig::default();
    cfg.AddHostKey(ssh::ParsePrivateKey(host_key_pem().as_bytes()).unwrap());
    if with_password {
        cfg.PasswordCallback = Some(Arc::new(|c: &dyn ConnMetadata, p: &[u8]| Box::pin(password_auth(c, p))));
    }
    if with_cert {
        cfg.PublicKeyCallback = Some(Arc::new(|c: &dyn ConnMetadata, k: Arc<dyn ssh::PublicKey>| {
            Box::pin(cert_auth(c, k))
        }));
    }
    let handle: ssh::SessionHandler = Arc::new(move |channel, _conn| {
        let h = handlers.clone();
        tokio::spawn(async move {
            let _ = sftp::NewRequestServer(channel, h, sftp::WithRSAllocator())
                .Serve()
                .await;
        });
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
    let ca = PrivateKey::from(Ed25519Keypair::from_seed(&[9u8; 32]));
    let mut b =
        certificate::Builder::new(vec![1u8; 32], user_key().public_key().key_data().clone(), 0, u64::MAX).unwrap();
    b.cert_type(certificate::CertType::User).unwrap();
    b.key_id("test").unwrap();
    b.valid_principal(principal).unwrap();
    b.sign(&ca).unwrap()
}

struct Sftp {
    io: russh::ChannelStream<client::Msg>,
    next: u32,
}

async fn connect(port: i32, user: &str, auth: Auth) -> Result<Option<Sftp>> {
    let mut sess = client::connect(Arc::new(client::Config::default()), ("127.0.0.1", port as u16), Accept).await?;
    let ok = match auth {
        Auth::Password(p) => sess.authenticate_password(user, p).await?.success(),
        Auth::Cert(principal) => sess
            .authenticate_openssh_cert(user, user_key(), user_cert(principal))
            .await?
            .success(),
    };
    if !ok {
        return Ok(None);
    }
    let ch = sess.channel_open_session().await?;
    ch.request_subsystem(true, "sftp").await?;
    let mut s = Sftp {
        io: ch.into_stream(),
        next: 0,
    };
    s.io.write_all(&[0, 0, 0, 5, 1, 0, 0, 0, 3]).await?;
    let (t, _) = s.recv().await?;
    assert_eq!(t, 2, "SSH_FXP_VERSION");
    Ok(Some(s))
}

fn pstr(b: &mut Vec<u8>, s: &[u8]) {
    b.extend_from_slice(&(s.len() as u32).to_be_bytes());
    b.extend_from_slice(s);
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
        let mut c = Cur::new(&b);
        Ok((c.u32()?, c.string()?))
    }

    async fn open(&mut self, path: &str, pflags: u32) -> Result<String> {
        let mut b = Vec::new();
        pstr(&mut b, path.as_bytes());
        b.extend_from_slice(&pflags.to_be_bytes());
        b.extend_from_slice(&0u32.to_be_bytes());
        let (t, r) = self.call(3, &b).await?;
        assert_eq!(t, 102, "expected a handle");
        Cur::new(&r).string()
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
    assert!(connect(srv.port, "alice", Auth::Password("wrong"))
        .await
        .unwrap()
        .is_none());
    assert!(connect(srv.port, "mallory", Auth::Password("secret"))
        .await
        .unwrap()
        .is_none());
    let mut s = connect(srv.port, "alice", Auth::Password("secret"))
        .await
        .unwrap()
        .expect("password auth");

    // upload (chunks written in reverse order are put together by offset), then read it back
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
    assert_eq!((t, Cur::new(&r).bytes().unwrap()), (103, &b"helloworld"[..]));
    rb[h.len() + 4..h.len() + 12].copy_from_slice(&10u64.to_be_bytes());
    let (t, r) = s.call(5, &rb).await.unwrap();
    assert_eq!(t, 101);
    let mut c = Cur::new(&r);
    assert_eq!((c.u32().unwrap(), c.string().unwrap()), (1, "EOF".to_string()));

    // statuses: missing file -> no such file, unsupported operations, unknown handle
    assert_eq!(s.path_status(13, "/b/none", &[]).await.unwrap().0, 2);
    let mut rn = Vec::new();
    pstr(&mut rn, b"/b/other");
    assert_eq!(
        s.path_status(18, "/b/a.txt", &rn).await.unwrap(),
        (8, "operation unsupported".to_string())
    );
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
    assert!(
        connect(srv.port, "alice", Auth::Password("secret"))
            .await
            .unwrap()
            .is_none(),
        "no password callback"
    );
    assert!(connect(srv.port, "alice", Auth::Cert("alice")).await.unwrap().is_some());
    assert!(
        connect(srv.port, "alice", Auth::Cert("carol")).await.unwrap().is_none(),
        "principal mismatch"
    );
    srv.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dropped_connection_aborts_the_upload() {
    let srv = start(true, false).await;
    let mut s = connect(srv.port, "alice", Auth::Password("secret"))
        .await
        .unwrap()
        .unwrap();
    let h = s.open("/b/partial.bin", 0x1a).await.unwrap();
    assert_eq!(s.write_at(&h, 0, b"abc").await.unwrap(), 0);
    drop(s);
    for _ in 0..50 {
        if srv
            .mem
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("transfer-error"))
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let ev = srv.mem.events.lock().unwrap().clone();
    assert!(
        ev.iter().any(|e| e.starts_with("transfer-error /b/partial.bin")),
        "{:?}",
        ev
    );
    srv.task.abort();
}
