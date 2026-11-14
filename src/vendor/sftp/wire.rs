//! SFTP protocol version 3 packet codec (draft-ietf-secsh-filexfer-02), the server side of github.com/pkg/sftp v1.13.12
//! (packet.go / packet-typing.go): request parsing and response encoding.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;

pub const FXP_INIT: u8 = 1;
pub const FXP_VERSION: u8 = 2;
pub const FXP_OPEN: u8 = 3;
pub const FXP_CLOSE: u8 = 4;
pub const FXP_READ: u8 = 5;
pub const FXP_WRITE: u8 = 6;
pub const FXP_LSTAT: u8 = 7;
pub const FXP_FSTAT: u8 = 8;
pub const FXP_SETSTAT: u8 = 9;
pub const FXP_FSETSTAT: u8 = 10;
pub const FXP_OPENDIR: u8 = 11;
pub const FXP_READDIR: u8 = 12;
pub const FXP_REMOVE: u8 = 13;
pub const FXP_MKDIR: u8 = 14;
pub const FXP_RMDIR: u8 = 15;
pub const FXP_REALPATH: u8 = 16;
pub const FXP_STAT: u8 = 17;
pub const FXP_RENAME: u8 = 18;
pub const FXP_READLINK: u8 = 19;
pub const FXP_SYMLINK: u8 = 20;
pub const FXP_STATUS: u8 = 101;
pub const FXP_HANDLE: u8 = 102;
pub const FXP_DATA: u8 = 103;
pub const FXP_NAME: u8 = 104;
pub const FXP_ATTRS: u8 = 105;
pub const FXP_EXTENDED: u8 = 200;

/// maxMsgLength - the largest packet the server accepts (pkg/sftp: 256 KiB).
pub const MAX_MSG_LENGTH: u32 = 256 * 1024;
/// The protocol version and extensions announced in SSH_FXP_VERSION (pkg/sftp supportedSFTPExtensions).
pub const PROTOCOL_VERSION: u32 = 3;
pub const EXTENSIONS: [(&str, &str); 3] = [
    ("hardlink@openssh.com", "1"),
    ("posix-rename@openssh.com", "1"),
    ("statvfs@openssh.com", "2"),
];

/// A parsed request packet.
#[derive(Debug, Clone, PartialEq)]
pub struct Pkt {
    pub id: u32,
    pub op: Op,
}

/// The operation carried by a request packet.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Init,
    Open {
        path: String,
        pflags: u32,
        attrs: Vec<u8>,
    },
    Close {
        handle: String,
    },
    Read {
        handle: String,
        offset: u64,
        len: u32,
    },
    Write {
        handle: String,
        offset: u64,
        data: Vec<u8>,
    },
    Lstat {
        path: String,
    },
    Fstat {
        handle: String,
    },
    Setstat {
        path: String,
        flags: u32,
        attrs: Vec<u8>,
    },
    Fsetstat {
        handle: String,
        flags: u32,
        attrs: Vec<u8>,
    },
    Opendir {
        path: String,
    },
    Readdir {
        handle: String,
    },
    Remove {
        path: String,
    },
    Mkdir {
        path: String,
        flags: u32,
        attrs: Vec<u8>,
    },
    Rmdir {
        path: String,
    },
    Realpath {
        path: String,
    },
    Stat {
        path: String,
    },
    Rename {
        old: String,
        new: String,
    },
    Readlink {
        path: String,
    },
    Symlink {
        target: String,
        link: String,
    },
    PosixRename {
        old: String,
        new: String,
    },
    StatVfs {
        path: String,
    },
    Hardlink {
        old: String,
        new: String,
    },
    /// an "extended" request pkg/sftp does not know: answered with SSH_FX_OP_UNSUPPORTED
    UnknownExt,
}

pub fn errShortPacket() -> Error {
    anyhow!("packet too short")
}

/// cursor over the body of a packet
pub struct Cur<'a>(&'a [u8]);

impl<'a> Cur<'a> {
    pub fn new(b: &'a [u8]) -> Cur<'a> {
        Cur(b)
    }
    pub fn u32(&mut self) -> Result<u32> {
        if self.0.len() < 4 {
            return Err(errShortPacket());
        }
        let (h, t) = self.0.split_at(4);
        self.0 = t;
        Ok(u32::from_be_bytes([h[0], h[1], h[2], h[3]]))
    }
    pub fn u64(&mut self) -> Result<u64> {
        let hi = self.u32()? as u64;
        Ok((hi << 32) | self.u32()? as u64)
    }
    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.u32()? as usize;
        if self.0.len() < n {
            return Err(errShortPacket());
        }
        let (h, t) = self.0.split_at(n);
        self.0 = t;
        Ok(h)
    }
    pub fn string(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(self.bytes()?).into_owned())
    }
    pub fn rest(&mut self) -> Vec<u8> {
        let r = self.0.to_vec();
        self.0 = &[];
        r
    }
}

fn parse_path(typ: u8, c: &mut Cur) -> Result<Option<Op>> {
    let op = match typ {
        FXP_LSTAT => Op::Lstat { path: c.string()? },
        FXP_OPENDIR => Op::Opendir { path: c.string()? },
        FXP_REMOVE => Op::Remove { path: c.string()? },
        FXP_RMDIR => Op::Rmdir { path: c.string()? },
        FXP_REALPATH => Op::Realpath { path: c.string()? },
        FXP_STAT => Op::Stat { path: c.string()? },
        FXP_READLINK => Op::Readlink { path: c.string()? },
        FXP_RENAME => Op::Rename {
            old: c.string()?,
            new: c.string()?,
        },
        FXP_SYMLINK => Op::Symlink {
            target: c.string()?,
            link: c.string()?,
        },
        _ => return Ok(None),
    };
    Ok(Some(op))
}

fn parse_attr(typ: u8, c: &mut Cur) -> Result<Option<Op>> {
    let op = match typ {
        FXP_OPEN => {
            let (path, pflags, _flags) = (c.string()?, c.u32()?, c.u32()?);
            Op::Open {
                path,
                pflags,
                attrs: c.rest(),
            }
        }
        FXP_SETSTAT => Op::Setstat {
            path: c.string()?,
            flags: c.u32()?,
            attrs: c.rest(),
        },
        FXP_FSETSTAT => Op::Fsetstat {
            handle: c.string()?,
            flags: c.u32()?,
            attrs: c.rest(),
        },
        FXP_MKDIR => Op::Mkdir {
            path: c.string()?,
            flags: c.u32()?,
            attrs: c.rest(),
        },
        _ => return Ok(None),
    };
    Ok(Some(op))
}

fn parse_handle(typ: u8, c: &mut Cur) -> Result<Option<Op>> {
    let op = match typ {
        FXP_CLOSE => Op::Close { handle: c.string()? },
        FXP_READ => Op::Read {
            handle: c.string()?,
            offset: c.u64()?,
            len: c.u32()?,
        },
        FXP_WRITE => {
            let handle = c.string()?;
            let offset = c.u64()?;
            Op::Write {
                handle,
                offset,
                data: c.bytes()?.to_vec(),
            }
        }
        FXP_FSTAT => Op::Fstat { handle: c.string()? },
        FXP_READDIR => Op::Readdir { handle: c.string()? },
        _ => return Ok(None),
    };
    Ok(Some(op))
}

fn parse_extended(c: &mut Cur) -> Result<Op> {
    let name = c.string()?;
    Ok(match name.as_str() {
        "statvfs@openssh.com" => Op::StatVfs { path: c.string()? },
        "posix-rename@openssh.com" => Op::PosixRename {
            old: c.string()?,
            new: c.string()?,
        },
        "hardlink@openssh.com" => Op::Hardlink {
            old: c.string()?,
            new: c.string()?,
        },
        _ => Op::UnknownExt,
    })
}

/// parse decodes one request packet (type byte plus body, without the length prefix). An error means the packet is
/// malformed or of an unknown type, and the session must be dropped (pkg/sftp closes the connection).
pub fn parse(typ: u8, body: &[u8]) -> Result<Pkt> {
    let mut c = Cur::new(body);
    if typ == FXP_INIT {
        let version = c.u32()?;
        return Ok(Pkt {
            id: version,
            op: Op::Init,
        });
    }
    let id = c.u32()?;
    let op = if typ == FXP_EXTENDED {
        parse_extended(&mut c)?
    } else {
        match parse_path(typ, &mut c)? {
            Some(op) => op,
            None => match parse_attr(typ, &mut c)? {
                Some(op) => op,
                None => parse_handle(typ, &mut c)?.ok_or_else(|| anyhow!("unhandled packet type: {}", typ))?,
            },
        }
    };
    Ok(Pkt { id, op })
}

/// A response packet.
#[derive(Debug, Clone)]
pub enum Resp {
    Version,
    Status { id: u32, code: u32, msg: String },
    Handle { id: u32, handle: String },
    Data { id: u32, data: Vec<u8> },
    Name { id: u32, entries: Vec<NameEntry> },
    Attrs { id: u32, attrs: Vec<u8> },
}

/// One SSH_FXP_NAME entry: file name, `ls -l` style long name and the wire encoded attributes.
#[derive(Debug, Clone)]
pub struct NameEntry {
    pub name: String,
    pub longname: String,
    pub attrs: Vec<u8>,
}

fn put_u32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_be_bytes());
}

fn put_string(b: &mut Vec<u8>, s: &[u8]) {
    put_u32(b, s.len() as u32);
    b.extend_from_slice(s);
}

fn encode_body(r: &Resp) -> Vec<u8> {
    let mut b = Vec::new();
    match r {
        Resp::Version => encode_version(&mut b),
        Resp::Status { id, code, msg } => {
            head(&mut b, FXP_STATUS, *id);
            put_u32(&mut b, *code);
            put_string(&mut b, msg.as_bytes());
            put_string(&mut b, b"");
        }
        Resp::Handle { id, handle } => {
            head(&mut b, FXP_HANDLE, *id);
            put_string(&mut b, handle.as_bytes());
        }
        Resp::Data { id, data } => {
            head(&mut b, FXP_DATA, *id);
            put_string(&mut b, data);
        }
        Resp::Name { id, entries } => encode_name(&mut b, *id, entries),
        Resp::Attrs { id, attrs } => {
            head(&mut b, FXP_ATTRS, *id);
            b.extend_from_slice(attrs);
        }
    }
    b
}

fn head(b: &mut Vec<u8>, typ: u8, id: u32) {
    b.push(typ);
    put_u32(b, id);
}

fn encode_version(b: &mut Vec<u8>) {
    b.push(FXP_VERSION);
    put_u32(b, PROTOCOL_VERSION);
    for (n, d) in EXTENSIONS.iter() {
        put_string(b, n.as_bytes());
        put_string(b, d.as_bytes());
    }
}

fn encode_name(b: &mut Vec<u8>, id: u32, entries: &[NameEntry]) {
    head(b, FXP_NAME, id);
    put_u32(b, entries.len() as u32);
    for e in entries {
        put_string(b, e.name.as_bytes());
        put_string(b, e.longname.as_bytes());
        b.extend_from_slice(&e.attrs);
    }
}

/// encode returns the response packet including its 4 byte length prefix.
pub fn encode(r: &Resp) -> Vec<u8> {
    let body = encode_body(r);
    let mut out = Vec::with_capacity(body.len() + 4);
    put_u32(&mut out, body.len() as u32);
    out.extend_from_slice(&body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(b: &mut Vec<u8>, v: &str) {
        put_string(b, v.as_bytes());
    }

    #[test]
    fn parses_open_write_and_extended() {
        let mut b = Vec::new();
        put_u32(&mut b, 7);
        s(&mut b, "/bkt/a.txt");
        put_u32(&mut b, 0x1a);
        put_u32(&mut b, 0);
        let p = parse(FXP_OPEN, &b).unwrap();
        assert_eq!(p.id, 7);
        assert_eq!(
            p.op,
            Op::Open {
                path: "/bkt/a.txt".into(),
                pflags: 0x1a,
                attrs: vec![]
            }
        );

        let mut w = Vec::new();
        put_u32(&mut w, 9);
        s(&mut w, "3");
        w.extend_from_slice(&5u64.to_be_bytes());
        put_string(&mut w, b"abc");
        assert_eq!(
            parse(FXP_WRITE, &w).unwrap().op,
            Op::Write {
                handle: "3".into(),
                offset: 5,
                data: b"abc".to_vec()
            }
        );

        let mut e = Vec::new();
        put_u32(&mut e, 1);
        s(&mut e, "nope@example.com");
        assert_eq!(parse(FXP_EXTENDED, &e).unwrap().op, Op::UnknownExt);
        assert!(parse(99, &[0, 0, 0, 1]).is_err());
        assert!(parse(FXP_STAT, &[0, 0, 0, 1, 0, 0, 0, 9]).is_err());
    }

    #[test]
    fn encodes_status_and_version() {
        let st = encode(&Resp::Status {
            id: 2,
            code: 1,
            msg: "EOF".into(),
        });
        assert_eq!(&st[..5], &[0, 0, 0, 20, FXP_STATUS]);
        assert_eq!(st.len(), 24);
        let v = encode(&Resp::Version);
        assert_eq!(v[4], FXP_VERSION);
        assert_eq!(&v[5..9], &[0, 0, 0, 3]);
    }
}
