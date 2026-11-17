//! Raw SFTP v3 client used by the SFTP differential tests (scripts/sftp_diff.sh): it speaks the protocol directly (no
//! OpenSSH client logic such as "is the destination a directory?" in front of every transfer), so the same script run
//! against the Go server and the Rust server shows the status codes, messages and attributes each of them answers.
//!
//!   sftp_probe <host:port> <user> <auth> <script-file>
//!   auth: pass:<password> | key:<private key file>[,cert:<certificate file>]
//!
//! Script commands (one per line, `#` starts a comment): put <local> <remote> [reverse] | get <remote> | ls <path> |
//! stat|lstat <path> | mkdir|rmdir|rm|realpath|readlink <path> | rename|posix-rename|hardlink <old> <new> |
//! symlink <target> <link> | chmod <path> <octal> | statvfs <path> | open <path> <pflags-hex> | rawext <name> | nop
use anyhow::{anyhow, bail, Result};
use russh::client::{self, Handler};
use russh::keys::{decode_secret_key, load_openssh_certificate, PrivateKeyWithHashAlg};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// a cursor over the body of a response packet
struct Cur<'a>(&'a [u8]);

impl<'a> Cur<'a> {
    fn new(b: &'a [u8]) -> Cur<'a> {
        Cur(b)
    }

    fn u32(&mut self) -> Result<u32> {
        let (h, t) = self.0.split_at_checked(4).ok_or_else(|| anyhow!("short packet"))?;
        self.0 = t;
        Ok(u32::from_be_bytes([h[0], h[1], h[2], h[3]]))
    }

    fn u64(&mut self) -> Result<u64> {
        let hi = self.u32()? as u64;
        Ok((hi << 32) | self.u32()? as u64)
    }

    fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.u32()? as usize;
        let (h, t) = self.0.split_at_checked(n).ok_or_else(|| anyhow!("short packet"))?;
        self.0 = t;
        Ok(h)
    }

    fn string(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(self.bytes()?).into_owned())
    }

    fn rest(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.0).to_vec()
    }
}

struct Accept;

impl Handler for Accept {
    type Error = anyhow::Error;
    async fn check_server_key(&mut self, _key: &russh::keys::PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

type Stream = russh::ChannelStream<client::Msg>;

struct Probe {
    io: Stream,
    next: u32,
    handles: Vec<String>,
}

#[derive(Debug)]
enum Resp {
    Status(u32, String),
    Handle(String),
    Data(Vec<u8>),
    Name(Vec<(String, String, String)>),
    Attrs(String),
    Other(u8),
}

fn put_str(b: &mut Vec<u8>, s: &[u8]) {
    b.extend_from_slice(&(s.len() as u32).to_be_bytes());
    b.extend_from_slice(s);
}

fn attrs_text(c: &mut Cur) -> Result<String> {
    let flags = c.u32()?;
    let mut parts = vec![format!("flags={:#x}", flags)];
    if flags & 1 != 0 {
        parts.push(format!("size={}", c.u64()?));
    }
    if flags & 2 != 0 {
        parts.push(format!("uid={} gid={}", c.u32()?, c.u32()?));
    }
    if flags & 4 != 0 {
        parts.push(format!("perm={:#o}", c.u32()?));
    }
    if flags & 8 != 0 {
        let (_a, _m) = (c.u32()?, c.u32()?);
        parts.push("times".to_string());
    }
    Ok(parts.join(" "))
}

// ls -l long names carry the modification time: keep everything but the date columns
fn norm_longname(l: &str) -> String {
    let f: Vec<&str> = l.split_whitespace().collect();
    if f.len() < 9 {
        return l.to_string();
    }
    format!(
        "{} {} {} {} {} <date> {}",
        f[0],
        f[1],
        f[2],
        f[3],
        f[4],
        f[8..].join(" ")
    )
}

fn parse_resp(typ: u8, body: &[u8]) -> Result<(u32, Resp)> {
    let mut c = Cur::new(body);
    let id = c.u32()?;
    let r = match typ {
        101 => Resp::Status(c.u32()?, c.string()?),
        102 => Resp::Handle(c.string()?),
        103 => Resp::Data(c.bytes()?.to_vec()),
        105 => Resp::Attrs(attrs_text(&mut c)?),
        104 => {
            let mut v = Vec::new();
            for _ in 0..c.u32()? {
                let (n, l) = (c.string()?, c.string()?);
                v.push((n, norm_longname(&l), attrs_text(&mut c)?));
            }
            Resp::Name(v)
        }
        t => Resp::Other(t),
    };
    Ok((id, r))
}

impl Probe {
    async fn send(&mut self, typ: u8, body: &[u8]) -> Result<()> {
        let mut p = ((body.len() + 1) as u32).to_be_bytes().to_vec();
        p.push(typ);
        p.extend_from_slice(body);
        self.io.write_all(&p).await?;
        Ok(self.io.flush().await?)
    }

    async fn recv(&mut self) -> Result<(u8, Vec<u8>)> {
        let mut l = [0u8; 4];
        self.io.read_exact(&mut l).await?;
        let mut b = vec![0u8; u32::from_be_bytes(l) as usize];
        self.io.read_exact(&mut b).await?;
        let t = b.remove(0);
        Ok((t, b))
    }

    async fn init(&mut self) -> Result<String> {
        self.send(1, &3u32.to_be_bytes()).await?;
        let (t, b) = self.recv().await?;
        let mut c = Cur::new(&b);
        let mut out = format!("version type={} v={}", t, c.u32()?);
        // the extension list of the server is unordered (a map): sorted, the transcripts of servers compare
        let mut exts = Vec::new();
        while let Ok(n) = c.string() {
            exts.push(format!(" {}={}", n, c.string()?));
        }
        exts.sort();
        out += &exts.concat();
        Ok(out)
    }

    // sends one request (the id is prepended) and waits for its response
    async fn call(&mut self, typ: u8, body: &[u8]) -> Result<Resp> {
        self.next += 1;
        let mut b = self.next.to_be_bytes().to_vec();
        b.extend_from_slice(body);
        self.send(typ, &b).await?;
        let (t, rb) = self.recv().await?;
        let (id, r) = parse_resp(t, &rb)?;
        if id != self.next {
            bail!("response id {} for request {}", id, self.next);
        }
        Ok(r)
    }

    async fn path_call(&mut self, typ: u8, path: &str, extra: &[u8]) -> Result<Resp> {
        let mut b = Vec::new();
        put_str(&mut b, path.as_bytes());
        b.extend_from_slice(extra);
        self.call(typ, &b).await
    }

    async fn open(&mut self, path: &str, pflags: u32) -> Result<Resp> {
        let mut extra = pflags.to_be_bytes().to_vec();
        extra.extend_from_slice(&0u32.to_be_bytes());
        self.path_call(3, path, &extra).await
    }

    async fn close(&mut self, handle: &str) -> Result<Resp> {
        let mut b = Vec::new();
        put_str(&mut b, handle.as_bytes());
        self.call(4, &b).await
    }
}

fn show(r: &Resp) -> String {
    match r {
        Resp::Status(c, m) => format!("STATUS {} {:?}", c, m),
        Resp::Handle(_) => "HANDLE".to_string(),
        Resp::Data(d) => format!("DATA {}", d.len()),
        Resp::Name(v) => v
            .iter()
            .map(|(n, l, a)| format!("\n    {} | {} | {}", n, l, a))
            .collect::<String>(),
        Resp::Attrs(a) => format!("ATTRS {}", a),
        Resp::Other(t) => format!("OTHER type {}", t),
    }
}

async fn put(p: &mut Probe, local: &str, remote: &str, reverse: bool) -> Result<String> {
    let data = std::fs::read(local)?;
    let h = match p.open(remote, 0x1a).await? {
        Resp::Handle(h) => h,
        other => return Ok(format!("open: {}", show(&other))),
    };
    let mut chunks: Vec<(usize, &[u8])> = data.chunks(32768).enumerate().collect();
    if reverse {
        chunks.reverse();
    }
    for (i, c) in chunks {
        let mut b = Vec::new();
        put_str(&mut b, h.as_bytes());
        b.extend_from_slice(&((i * 32768) as u64).to_be_bytes());
        put_str(&mut b, c);
        if let Resp::Status(code, m) = p.call(6, &b).await? {
            if code != 0 {
                let _ = p.close(&h).await?;
                return Ok(format!("write: STATUS {} {:?}", code, m));
            }
        }
    }
    Ok(format!("close: {}", show(&p.close(&h).await?)))
}

// writes the first `limit` bytes of a file and drops the connection without closing the handle
async fn put_partial(p: &mut Probe, local: &str, remote: &str, limit: usize) -> Result<String> {
    let data = std::fs::read(local)?;
    let h = match p.open(remote, 0x1a).await? {
        Resp::Handle(h) => h,
        other => return Ok(format!("open: {}", show(&other))),
    };
    for (i, c) in data[..limit.min(data.len())].chunks(32768).enumerate() {
        let mut b = Vec::new();
        put_str(&mut b, h.as_bytes());
        b.extend_from_slice(&((i * 32768) as u64).to_be_bytes());
        put_str(&mut b, c);
        p.call(6, &b).await?;
    }
    println!(
        "putpartial {} {} => wrote {} bytes, dropping the connection",
        local, remote, limit
    );
    std::process::exit(0)
}

async fn get(p: &mut Probe, remote: &str) -> Result<String> {
    let h = match p.open(remote, 1).await? {
        Resp::Handle(h) => h,
        other => return Ok(format!("open: {}", show(&other))),
    };
    let (mut off, mut hash) = (0u64, Sha256::new());
    loop {
        let mut b = Vec::new();
        put_str(&mut b, h.as_bytes());
        b.extend_from_slice(&off.to_be_bytes());
        b.extend_from_slice(&32768u32.to_be_bytes());
        match p.call(5, &b).await? {
            Resp::Data(d) => {
                off += d.len() as u64;
                hash.update(&d);
            }
            Resp::Status(1, m) => {
                let _ = p.close(&h).await?;
                return Ok(format!(
                    "read {} bytes sha256={:.12} end={:?}",
                    off,
                    hex::encode(hash.finalize()),
                    m
                ));
            }
            other => return Ok(format!("read: {}", show(&other))),
        }
    }
}

async fn ls(p: &mut Probe, path: &str) -> Result<String> {
    let h = match p.path_call(11, path, &[]).await? {
        Resp::Handle(h) => h,
        other => return Ok(format!("opendir: {}", show(&other))),
    };
    let mut out = String::new();
    loop {
        let mut b = Vec::new();
        put_str(&mut b, h.as_bytes());
        match p.call(12, &b).await? {
            Resp::Name(v) => out += &show(&Resp::Name(v)),
            other => {
                out += &format!("\n    end: {}", show(&other));
                break;
            }
        }
    }
    Ok(format!("{}\n    close: {}", out, show(&p.close(&h).await?)))
}

async fn ext(p: &mut Probe, name: &str, paths: &[&str]) -> Result<Resp> {
    let mut b = Vec::new();
    put_str(&mut b, name.as_bytes());
    for s in paths {
        put_str(&mut b, s.as_bytes());
    }
    p.call(200, &b).await
}

async fn run_line(p: &mut Probe, line: &str) -> Result<String> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let arg = |i: usize| w.get(i).copied().unwrap_or("");
    Ok(match w[0] {
        "put" => put(p, arg(1), arg(2), arg(3) == "reverse").await?,
        "get" => get(p, arg(1)).await?,
        "ls" => ls(p, arg(1)).await?,
        "stat" => show(&p.path_call(17, arg(1), &[]).await?),
        "lstat" => show(&p.path_call(7, arg(1), &[]).await?),
        "mkdir" => show(&p.path_call(14, arg(1), &0u32.to_be_bytes()).await?),
        "rmdir" => show(&p.path_call(15, arg(1), &[]).await?),
        "rm" => show(&p.path_call(13, arg(1), &[]).await?),
        "realpath" => show(&p.path_call(16, arg(1), &[]).await?),
        "readlink" => show(&p.path_call(19, arg(1), &[]).await?),
        "rename" | "symlink" => {
            let mut x = Vec::new();
            put_str(&mut x, arg(2).as_bytes());
            show(&p.path_call(if w[0] == "rename" { 18 } else { 20 }, arg(1), &x).await?)
        }
        "chmod" => {
            let mode = u32::from_str_radix(arg(2), 8)?;
            let mut x = 4u32.to_be_bytes().to_vec();
            x.extend_from_slice(&mode.to_be_bytes());
            show(&p.path_call(9, arg(1), &x).await?)
        }
        "posix-rename" => show(&ext(p, "posix-rename@openssh.com", &[arg(1), arg(2)]).await?),
        "hardlink" => show(&ext(p, "hardlink@openssh.com", &[arg(1), arg(2)]).await?),
        "statvfs" => show(&ext(p, "statvfs@openssh.com", &[arg(1)]).await?),
        "rawext" => show(&ext(p, arg(1), &[]).await?),
        "open" => match p.open(arg(1), u32::from_str_radix(arg(2), 16)?).await? {
            Resp::Handle(h) => {
                p.handles.push(h);
                "HANDLE (kept)".to_string()
            }
            other => show(&other),
        },
        "closeall" => {
            let hs = std::mem::take(&mut p.handles);
            let mut out = Vec::new();
            for h in hs {
                out.push(show(&p.close(&h).await?));
            }
            out.join("; ")
        }
        "putpartial" => put_partial(p, arg(1), arg(2), arg(3).parse()?).await?,
        "nop" => String::new(),
        other => bail!("unknown command {}", other),
    })
}

async fn authenticate(sess: &mut client::Handle<Accept>, user: &str, auth: &str) -> Result<bool> {
    if let Some(pw) = auth.strip_prefix("pass:") {
        return Ok(sess.authenticate_password(user, pw).await?.success());
    }
    let spec = auth.strip_prefix("key:").ok_or_else(|| anyhow!("bad auth {}", auth))?;
    let mut parts = spec.split(",cert:");
    let key = Arc::new(decode_secret_key(
        &std::fs::read_to_string(parts.next().unwrap_or(""))?,
        None,
    )?);
    match parts.next() {
        Some(cert) => Ok(sess
            .authenticate_openssh_cert(user, key, load_openssh_certificate(cert)?)
            .await?
            .success()),
        None => Ok(sess
            .authenticate_publickey(user, PrivateKeyWithHashAlg::new(key, None))
            .await?
            .success()),
    }
}

async fn connect(addr: &str, user: &str, auth: &str) -> Result<Option<Probe>> {
    let mut sess = client::connect(Arc::new(client::Config::default()), addr, Accept).await?;
    if !authenticate(&mut sess, user, auth).await? {
        return Ok(None);
    }
    let ch = sess.channel_open_session().await?;
    ch.request_subsystem(true, "sftp").await?;
    Ok(Some(Probe {
        io: ch.into_stream(),
        next: 0,
        handles: Vec::new(),
    }))
}

#[tokio::main]
async fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 5 {
        bail!("usage: sftp_probe <host:port> <user> <auth> <script>");
    }
    let mut p = match connect(&a[1], &a[2], &a[3]).await {
        Ok(Some(p)) => p,
        Ok(None) => {
            println!("AUTH FAILED");
            return Ok(());
        }
        Err(e) => {
            println!("CONNECT FAILED: {}", e);
            return Ok(());
        }
    };
    println!("{}", p.init().await?);
    for line in std::fs::read_to_string(&a[4])?
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let started = std::time::Instant::now();
        let outcome = run_line(&mut p, line).await;
        if std::env::var("PROBE_TIMES").is_ok() {
            eprintln!("{} took {:?}", line, started.elapsed());
        }
        match outcome {
            Ok(r) => println!("{} => {}", line, r),
            Err(e) => println!("{} => ERROR {}", line, e),
        }
    }
    Ok(())
}
