use tokio::io::AsyncReadExt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State(pub u8);
pub const STATE_SERVER_SIDE: State = State(0x1);
pub const STATE_CLIENT_SIDE: State = State(0x2);

impl State {
    pub fn client_side(&self) -> bool {
        self.0 & 0x2 != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OpCode(pub u8);
pub(crate) const OP_CONTINUATION: OpCode = OpCode(0x0);
pub const OP_BINARY: OpCode = OpCode(0x2);
pub(crate) const OP_CLOSE: OpCode = OpCode(0x8);
pub const OP_PING: OpCode = OpCode(0x9);
pub const OP_PONG: OpCode = OpCode(0xa);

impl OpCode {
    pub(crate) fn is_control(&self) -> bool {
        self.0 & 0x8 != 0
    }
}

pub(crate) const MAX_HEADER_SIZE: usize = 14;

// MaxFrameLength bounds the payload length a frame header may announce (the wire length is peer-controlled and
// sizes buffers); no legitimate grid frame comes near it. Control frames are limited to 125 bytes (RFC 6455 5.5).
pub(crate) const MAX_FRAME_LENGTH: i64 = 1 << 30;
pub(crate) const MAX_CONTROL_LENGTH: i64 = 125;
// MaxPrealloc bounds what a reader reserves up front for an announced length; the buffer then grows with the
// bytes that actually arrive, so a lying header cannot reserve memory by itself.
pub(crate) const MAX_PREALLOC: usize = 1 << 20;

#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub fin: bool,
    pub rsv: u8,
    pub op_code: OpCode,
    pub masked: bool,
    pub mask: [u8; 4],
    pub length: i64,
}

pub struct Frame<'a> {
    pub header: Header,
    pub payload: &'a mut [u8],
}


pub(crate) fn new_frame<'a>(op: OpCode, fin: bool, payload: &'a mut [u8]) -> Frame<'a> {
    Frame { header: Header { fin: fin, rsv: 0, op_code: op, masked: false, mask: [0; 4], length: payload.len() as i64 }, payload: payload }
}

// MaskFrameInPlace masks frame with a random mask.
pub(crate) fn mask_frame_in_place<'a>(mut f: Frame<'a>) -> Frame<'a> {
    let mask: [u8; 4] = rand::random();
    f.header.masked = true;
    f.header.mask = mask;
    cipher(f.payload, mask, 0);
    f
}

pub(crate) fn cipher(payload: &mut [u8], mask: [u8; 4], offset: usize) {
    for (i, byte) in payload.iter_mut().enumerate() {
        *byte ^= mask[(offset + i) % 4];
    }
}

// readLength decodes the payload length of a frame header from its 7-bit field (126/127 select the 16/64-bit forms);
// a 64-bit length above MaxFrameLength (which includes every one with the top bit set) is refused.
async fn read_length(reader: &mut (dyn tokio::io::AsyncRead + Unpin + Send), n7: u8) -> std::io::Result<i64> {
    match n7 {
        126 => {
            let mut buffer = [0u8; 2];
            reader.read_exact(&mut buffer).await?;
            Ok(u16::from_be_bytes(buffer) as i64)
        }
        127 => {
            let mut buffer = [0u8; 8];
            reader.read_exact(&mut buffer).await?;
            let length = u64::from_be_bytes(buffer);
            if length > MAX_FRAME_LENGTH as u64 {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "header length is unexpected"));
            }
            Ok(length as i64)
        }
        n => Ok(n as i64),
    }
}

// ReadHeader reads a frame header from r.
pub async fn read_header(reader: &mut (dyn tokio::io::AsyncRead + Unpin + Send)) -> std::io::Result<Header> {
    let mut bytes = [0u8; 2];
    reader.read_exact(&mut bytes).await?;
    let mut header = Header { fin: bytes[0] & 0x80 != 0, rsv: (bytes[0] & 0x70) >> 4, op_code: OpCode(bytes[0] & 0x0f), masked: bytes[1] & 0x80 != 0, mask: [0; 4], length: 0 };
    header.length = read_length(reader, bytes[1] & 0x7f).await?;
    if header.op_code.is_control() && header.length > MAX_CONTROL_LENGTH {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "control frame payload too large"));
    }
    if header.masked {
        reader.read_exact(&mut header.mask).await?;
    }
    Ok(header)
}
