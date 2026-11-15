//! The request loop of pkg/sftp's RequestServer (request-server.go, request.go, packet-manager.go): packets are read
//! from the channel, reads and writes run concurrently (8 workers) while everything else is handled in order, and the
//! responses are written back in the order of the requests. Every open handle keeps the state of its request
//! (reader / writer / lister) until it is closed.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
use s3lite_ctx::Ctx;
use super::ls;
use super::wire::{self, NameEntry, Op, Pkt, Resp};
use super::*;
use parking_lot::Mutex;
use s3lite_sysio::fsmode::FileMode;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::{mpsc, oneshot, Semaphore};

// SftpServerWorkerCount: the number of concurrent read / write workers
const WORKERS: u32 = 8;
// MaxFilelist: the number of directory entries returned by one SSH_FXP_READDIR
const MAX_FILELIST: usize = 100;
const DEFAULT_MAX_TX_PACKET: u32 = 1 << 15;

type Pending = (u32, oneshot::Receiver<Resp>);

#[derive(Default)]
struct State {
    reader: Option<Arc<dyn ReaderAt>>,
    writer: Option<Arc<dyn WriterAt>>,
    lister: Option<Arc<dyn ListerAt>>,
    lsoffset: i64,
}

// an open handle: the request that created it plus its reader / writer / lister
struct Open {
    req: Request,
    cancel: Ctx,
    st: Mutex<State>,
}

pub(super) struct Shared {
    handlers: Handlers,
    max_tx: u32,
    ctx: Ctx,
    count: AtomicUsize,
    open: Mutex<HashMap<String, Arc<Open>>>,
}

// path.Clean of a slash separated path
fn clean_slashes(p: &str) -> String {
    let rooted = p.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." if out.last().map_or(false, |l| *l != "..") => {
                out.pop();
            }
            ".." if rooted => {}
            s => out.push(s),
        }
    }
    let body = out.join("/");
    match (rooted, body.is_empty()) {
        (true, _) => format!("/{}", body),
        (false, true) => ".".to_string(),
        (false, false) => body,
    }
}

fn cleanPathWithBase(base: &str, p: &str) -> String {
    let c = clean_slashes(p);
    if c.starts_with('/') {
        c
    } else {
        clean_slashes(&format!("{}/{}", base, c))
    }
}

fn status(id: u32, r: Result<()>) -> Resp {
    match r {
        Ok(()) => Resp::Status {
            id,
            code: sshFxOk,
            msg: String::new(),
        },
        Err(e) => status_err(id, &e),
    }
}

fn status_err(id: u32, e: &Error) -> Resp {
    let (code, msg) = statusFromError(e);
    Resp::Status { id, code, msg }
}

fn status_msg(id: u32, msg: &str) -> Resp {
    Resp::Status {
        id,
        code: sshFxFailure,
        msg: msg.to_string(),
    }
}

fn ebadf(id: u32) -> Resp {
    status_msg(id, "bad file descriptor")
}

// a name packet with one entry (REALPATH, READLINK): the name doubles as the long name, the attributes are empty
fn single_name(id: u32, name: String) -> Resp {
    Resp::Name {
        id,
        entries: vec![NameEntry {
            name: name.clone(),
            longname: name,
            attrs: ls::emptyFileStat(),
        }],
    }
}

fn unsupported(id: u32) -> Resp {
    status_err(id, &ErrSSHFxOpUnsupported.clone().into())
}

fn enoent(id: u32, op: &str, path: &str) -> Resp {
    Resp::Status {
        id,
        code: sshFxNoSuchFile,
        msg: format!("{} {}: no such file or directory", op, path),
    }
}

// offload runs a possibly blocking handler call (pipes, wait groups) on the blocking thread pool
async fn offload<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| anyhow!("sftp: handler task failed: {}", e))
}

fn blank_info() -> Arc<FileInfo> {
    Arc::new(FileInfo::new("", 0, FileMode(0), Default::default(), false))
}

impl Open {
    // Request.close: the lister, then the writer's and the reader's io.Closer (first error wins), then the context
    async fn close(&self) -> Result<()> {
        let (writer, reader) = {
            let mut st = self.st.lock();
            st.lister = None;
            (st.writer.take(), st.reader.take())
        };
        let mut err = None;
        if let Some(w) = writer {
            err = offload(move || w.Close()).await.and_then(|r| r).err();
        }
        if let Some(r) = reader {
            let e2 = r.Close().await;
            err = err.or(e2.err());
        }
        self.cancel.cancel();
        err.map_or(Ok(()), Err)
    }

    // Request.transferError
    async fn transfer_error(&self, err: &Error) {
        let writer = self.st.lock().writer.clone();
        if let Some(w) = writer {
            let msg = anyhow!("{}", err);
            let _ = offload(move || w.TransferError(&msg)).await;
        }
    }
}

fn path_request(op: &Op) -> Option<Request> {
    let (method, path) = match op {
        Op::Lstat { path } => ("Lstat", path),
        Op::Remove { path } => ("Remove", path),
        Op::Rmdir { path } => ("Rmdir", path),
        Op::Stat { path } => ("Stat", path),
        Op::Readlink { path } => ("Readlink", path),
        Op::Mkdir { path, .. } => ("Mkdir", path),
        Op::Setstat { path, .. } => ("Setstat", path),
        _ => return pair_request(op),
    };
    let mut r = Request::new(method, &cleanPathWithBase("/", path));
    if let Op::Setstat { flags, attrs, .. } = op {
        r.Flags = *flags;
        r.Attrs = attrs.clone();
    }
    Some(r)
}

// requests that carry two paths
fn pair_request(op: &Op) -> Option<Request> {
    let (method, from, to) = match op {
        Op::Rename { old, new } => ("Rename", old, new),
        Op::PosixRename { old, new } => ("PosixRename", old, new),
        Op::Hardlink { old, new } => ("Link", old, new),
        Op::Symlink { target, link } => ("Symlink", target, link),
        _ => return None,
    };
    let mut r = Request::new(method, &cleanPathWithBase("/", from));
    r.Target = cleanPathWithBase("/", to);
    if let Op::Symlink { target, .. } = op {
        r.Filepath = target.clone();
    }
    Some(r)
}

fn handle_of(op: &Op) -> Option<&str> {
    match op {
        Op::Read { handle, .. }
        | Op::Write { handle, .. }
        | Op::Fstat { handle }
        | Op::Fsetstat { handle, .. }
        | Op::Readdir { handle } => Some(handle),
        _ => None,
    }
}

impl Shared {
    pub(super) fn new(handlers: Handlers, opts: &RequestServerOption, ctx: Ctx) -> Shared {
        let max_tx = if opts.maxTxPacket >= DEFAULT_MAX_TX_PACKET {
            opts.maxTxPacket
        } else {
            DEFAULT_MAX_TX_PACKET
        };
        Shared {
            handlers,
            max_tx,
            ctx,
            count: AtomicUsize::new(0),
            open: Mutex::new(HashMap::new()),
        }
    }

    fn get(&self, handle: &str) -> Option<Arc<Open>> {
        self.open.lock().get(handle).cloned()
    }

    // the RequestServer.nextRequest + requestFromPacket of an Open / Opendir packet
    fn register(&self, path: &str, flags: u32, attrs: Vec<u8>) -> (String, Arc<Open>) {
        let ctx = self.ctx.child(); let cancel = ctx.clone();
        let mut req = Request::new("", &cleanPathWithBase("/", path));
        req.Flags = flags;
        req.Attrs = attrs;
        req.ctx = Some(ctx);
        let handle = (self.count.fetch_add(1, Ordering::SeqCst) + 1).to_string();
        let open = Arc::new(Open {
            req,
            cancel,
            st: Mutex::new(State::default()),
        });
        self.open.lock().insert(handle.clone(), open.clone());
        (handle, open)
    }

    async fn close_request(&self, handle: &str) -> Result<()> {
        let open = self.open.lock().remove(handle);
        match open {
            Some(o) => o.close().await,
            None => Err(anyhow!("bad file descriptor")),
        }
    }

    // the end of Serve: every handle still open is told about the failed transfer (if any) and closed
    pub(super) async fn abort_all(&self, err: Option<&Error>) {
        let all: Vec<Arc<Open>> = self.open.lock().drain().map(|(_, o)| o).collect();
        let e = err.map(|e| {
            if IsEOF(e) {
                anyhow!("unexpected EOF")
            } else {
                anyhow!("{}", e)
            }
        });
        for o in all {
            if let Some(e) = &e {
                o.transfer_error(e).await;
            }
            let _ = o.close().await;
        }
    }

    /// handle answers one request packet.
    pub(super) async fn handle(&self, p: Pkt) -> Resp {
        let id = p.id;
        match &p.op {
            Op::Init => return Resp::Version,
            Op::Close { handle } => return status(id, self.close_request(handle).await),
            Op::Realpath { path } => return self.realpath(id, path),
            Op::Open { .. } | Op::Opendir { .. } => return self.open_op(p).await,
            Op::StatVfs { .. } | Op::UnknownExt => return unsupported(id),
            _ => {}
        }
        if let Some(h) = handle_of(&p.op) {
            return self.handle_op(id, h, &p.op).await;
        }
        match path_request(&p.op) {
            Some(req) => self.path_op(id, req).await,
            None => unsupported(id),
        }
    }

    fn realpath(&self, id: u32, path: &str) -> Resp {
        single_name(id, cleanPathWithBase("/", path))
    }

    async fn open_op(&self, p: Pkt) -> Resp {
        let (path, flags, attrs, dir) = match p.op {
            Op::Open { path, pflags, attrs } => (path, pflags, attrs, false),
            Op::Opendir { path } => (path, 0, Vec::new(), true),
            _ => return unsupported(p.id),
        };
        let (handle, open) = self.register(&path, flags, attrs);
        let res = if dir {
            self.opendir(&open).await
        } else {
            self.open_file(&open).await
        };
        match res {
            Ok(()) => Resp::Handle { id: p.id, handle },
            Err(e) => {
                // if we return an error we have to remove the handle from the active ones
                let _ = self.close_request(&handle).await;
                status_err(p.id, &e)
            }
        }
    }

    async fn opendir(&self, o: &Open) -> Result<()> {
        let mut req = o.req.clone();
        req.Method = "List".to_string();
        let la = self.handlers.FileList.Filelist(&req).await?;
        o.st.lock().lister = Some(Arc::from(la));
        Ok(())
    }

    // Request.open: write / append / create / truncate open for writing, read opens for reading
    async fn open_file(&self, o: &Open) -> Result<()> {
        let fl = o.req.Pflags();
        let mut req = o.req.clone();
        if fl.Write || fl.Append || fl.Creat || fl.Trunc {
            req.Method = "Put".to_string();
            let w = self.handlers.FilePut.Filewrite(&req).await?;
            o.st.lock().writer = Some(w);
        } else if fl.Read {
            req.Method = "Get".to_string();
            let r = self.handlers.FileGet.Fileread(&req).await?;
            o.st.lock().reader = Some(r);
        } else {
            return Err(anyhow!("bad file flags"));
        }
        Ok(())
    }

    async fn handle_op(&self, id: u32, handle: &str, op: &Op) -> Resp {
        let o = match self.get(handle) {
            Some(o) => o,
            None => return ebadf(id),
        };
        let path = cleanPathWithBase("/", &o.req.Filepath);
        match op {
            Op::Read { offset, len, .. } => self.read(id, &o, *offset, *len).await,
            Op::Write { offset, data, .. } => self.write(id, &o, *offset, data.clone()).await,
            Op::Readdir { .. } => self.readdir(id, &o),
            Op::Fsetstat { flags, attrs, .. } => {
                let mut r = Request::new("Setstat", &path);
                r.Flags = *flags;
                r.Attrs = attrs.clone();
                self.call(id, &r).await
            }
            _ => self.call(id, &Request::new("Stat", &path)).await,
        }
    }

    async fn path_op(&self, id: u32, mut req: Request) -> Resp {
        let ctx = self.ctx.child(); let cancel = ctx.clone();
        req.ctx = Some(ctx);
        let resp = self.call(id, &req).await;
        cancel.cancel();
        resp
    }

    // Request.call for the path based methods
    async fn call(&self, id: u32, r: &Request) -> Resp {
        match r.Method.as_str() {
            "Setstat" | "Rename" | "Rmdir" | "Mkdir" | "Link" | "Symlink" | "Remove" | "PosixRename" => {
                self.filecmd(id, r).await
            }
            "Stat" | "Lstat" | "Readlink" => self.filestat(id, r).await,
            m => status_err(id, &anyhow!("unexpected method: {}", m)),
        }
    }

    async fn filecmd(&self, id: u32, r: &Request) -> Resp {
        let mut req = r.clone();
        if req.Method == "PosixRename" {
            req.Method = "Rename".to_string();
        }
        status(id, self.handlers.FileCmd.Filecmd(&req).await)
    }

    async fn filestat(&self, id: u32, r: &Request) -> Resp {
        let mut req = r.clone();
        if req.Method == "Lstat" {
            req.Method = "Stat".to_string();
        }
        let lister = match self.handlers.FileList.Filelist(&req).await {
            Ok(l) => l,
            Err(e) => return status_err(id, &e),
        };
        let mut one = [blank_info()];
        let (n, err) = lister.ListAt(&mut one, 0);
        if let Some(e) = err.filter(|e| !IsEOF(e)) {
            return status_err(id, &e);
        }
        if n == 0 {
            return enoent(id, &req.Method.to_lowercase(), &req.Filepath);
        }
        if req.Method == "Readlink" {
            return single_name(id, one[0].name.clone());
        }
        Resp::Attrs {
            id,
            attrs: ls::marshalFileInfo(&one[0]),
        }
    }

    async fn read(&self, id: u32, o: &Open, offset: u64, len: u32) -> Resp {
        let reader = o.st.lock().reader.clone();
        let rd = match reader {
            Some(r) => r,
            None => return status_msg(id, "unexpected read packet"),
        };
        let want = len.min(self.max_tx) as usize;
        let mut buf = vec![0u8; want];
        match rd.ReadAt(&mut buf, offset as i64).await {
            Err(e) => status_err(id, &e),
            Ok(0) if want > 0 => status_err(id, &EOF()),
            Ok(n) => {
                buf.truncate(n);
                Resp::Data { id, data: buf }
            }
        }
    }

    async fn write(&self, id: u32, o: &Open, offset: u64, data: Vec<u8>) -> Resp {
        let writer = o.st.lock().writer.clone();
        let wr = match writer {
            Some(w) => w,
            None => return status_msg(id, "unexpected write packet"),
        };
        match offload(move || wr.WriteAt(&data, offset as i64)).await.and_then(|r| r) {
            Ok(_) => status(id, Ok(())),
            Err(e) => status_err(id, &e),
        }
    }

    fn readdir(&self, id: u32, o: &Open) -> Resp {
        let lister = o.st.lock().lister.clone();
        let la = match lister {
            Some(l) => l,
            None => return status_msg(id, "unexpected dir packet"),
        };
        let offset = o.st.lock().lsoffset;
        let mut finfo = vec![blank_info(); MAX_FILELIST];
        let (n, err) = la.ListAt(&mut finfo, offset);
        o.st.lock().lsoffset += n as i64;
        if let Some(e) = err.filter(|e| !IsEOF(e) || n == 0) {
            return status_err(id, &e);
        }
        let entries = finfo[..n]
            .iter()
            .map(|fi| NameEntry {
                name: fi.name.clone(),
                longname: ls::runLs(fi),
                attrs: ls::marshalFileInfo(fi),
            })
            .collect();
        Resp::Name { id, entries }
    }
}

// recvPacket: length prefixed packet, returns the type byte and the packet body
async fn recv_packet(rd: &mut ReadHalf<Box<dyn Stream>>) -> Result<(u8, Vec<u8>)> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        let n = rd.read(&mut len[got..]).await?;
        if n == 0 {
            return Err(if got == 0 {
                EOF()
            } else {
                anyhow!("error reading packet length: {} of 4", got)
            });
        }
        got += n;
    }
    let length = u32::from_be_bytes(len);
    if length > wire::MAX_MSG_LENGTH {
        return Err(anyhow!("packet too long"));
    }
    if length == 0 {
        return Err(wire::errShortPacket());
    }
    let eof = |_| anyhow!("unexpected EOF");
    let typ = rd.read_u8().await.map_err(eof)?;
    let mut body = vec![0u8; length as usize - 1];
    rd.read_exact(&mut body).await.map_err(eof)?;
    Ok((typ, body))
}

async fn write_loop(mut wr: WriteHalf<Box<dyn Stream>>, mut rx: mpsc::Receiver<Pending>) -> Result<()> {
    while let Some((id, orx)) = rx.recv().await {
        let resp = orx.await.unwrap_or_else(|_| status_msg(id, "internal error"));
        wr.write_all(&wire::encode(&resp)).await?;
        wr.flush().await?;
    }
    wr.shutdown().await?;
    Ok(())
}

// reads and writes run concurrently on up to WORKERS tasks, everything else is answered in order by the read loop
async fn dispatch(sh: &Arc<Shared>, sem: &Arc<Semaphore>, tx: &mpsc::Sender<Pending>, pkt: Pkt) -> Result<()> {
    let (otx, orx) = oneshot::channel();
    let permit = match pkt.op {
        Op::Read { .. } | Op::Write { .. } => Some(sem.clone().acquire_owned().await?),
        _ => None,
    };
    tx.send((pkt.id, orx))
        .await
        .map_err(|_| anyhow!("sftp: the response writer is gone"))?;
    if let Some(permit) = permit {
        let sh = sh.clone();
        tokio::spawn(async move {
            let resp = sh.handle(pkt).await;
            drop(permit);
            let _ = otx.send(resp);
        });
        return Ok(());
    }
    // wait for reads / writes to finish when a file is closed
    let _all = match pkt.op {
        Op::Close { .. } => Some(sem.acquire_many(WORKERS).await?),
        _ => None,
    };
    let _ = otx.send(sh.handle(pkt).await);
    Ok(())
}

async fn read_loop(
    sh: &Arc<Shared>,
    mut rd: ReadHalf<Box<dyn Stream>>,
    tx: mpsc::Sender<Pending>,
    closed: &tokio::sync::Notify,
) -> Result<()> {
    let sem = Arc::new(Semaphore::new(WORKERS as usize));
    loop {
        let (typ, body) = tokio::select! {
            r = recv_packet(&mut rd) => r?,
            _ = closed.notified() => return Ok(()),
        };
        let pkt = wire::parse(typ, &body)?;
        dispatch(sh, &sem, &tx, pkt).await?;
    }
}

impl RequestServer {
    /// Serve requests for user session
    pub async fn Serve(&self) -> Result<()> {
        let io = self
            .io
            .lock()
            .take()
            .ok_or_else(|| anyhow!("sftp: the request server was already served"))?;
        let (rd, wr) = tokio::io::split(io);
        let ctx = Ctx::background().child();
        let shared = Arc::new(Shared::new(self.handlers.clone(), &self.opts, ctx.clone()));
        let (tx, rx) = mpsc::channel(2 * WORKERS as usize);
        let writer = tokio::spawn(write_loop(wr, rx));
        let err = read_loop(&shared, rd, tx, &self.closed).await;
        let _ = writer.await;
        // make sure all open requests are properly closed (eg. possible on dropped connections, client crashes, etc.)
        shared.abort_all(err.as_ref().err()).await;
        ctx.cancel();
        err
    }
}
