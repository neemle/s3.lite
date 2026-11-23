use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use crate::internal::grid::connection::{ConnWriterRef, ws};
use crate::internal::grid::connection::WsWriter;
use crate::prelude::Result;

pub(crate) fn io_eof() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Other, "EOF")
}

// errors.Is(err, io.EOF)
pub fn is_eof(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::Other && error.to_string() == "EOF"
}

#[derive(Debug)]
pub(crate) struct ClosedError {
    pub code: u16,
    pub reason: String,
}
impl std::fmt::Display for ClosedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ws closed: {} {}", self.code, self.reason)
    }
}
impl std::error::Error for ClosedError {}

// Reader reads message payload frame by frame (wsutil.Reader).
pub struct Reader<'a, S> {
    pub source: S,
    pub state: ws::State,
    pub check_utf8: bool,
    pub skip_header_check: bool,
    pub on_intermediate: Option<ConnWriterRef<'a>>, // control frame handler writer
    pub frame: Option<ws::Header>,
    pub remain: i64,
    pub mask_pos: usize,
}

impl<'a, S: tokio::io::AsyncRead + Unpin + Send> Reader<'a, S> {
    pub fn new(source: S, state: ws::State, ctrl: Option<ConnWriterRef<'a>>) -> Reader<'a, S> {
        Reader { source: source, state: state, check_utf8: true, skip_header_check: false, on_intermediate: ctrl, frame: None, remain: 0, mask_pos: 0 }
    }

    // NextFrame prepares r to read the next frame. Remaining unread payload is discarded.
    pub(crate) async fn next_frame(&mut self) -> std::io::Result<ws::Header> {
        if self.frame.is_some() && self.remain > 0 {
            self.discard().await?;
        }
        let header = ws::read_header(&mut self.source).await?;
        self.frame = Some(header);
        self.remain = header.length;
        self.mask_pos = 0;
        Ok(header)
    }

    // Discard the rest of the current frame.
    pub async fn discard(&mut self) -> std::io::Result<()> {
        let mut temporary = [0u8; 1024];
        while self.remain > 0 {
            let n = std::cmp::min(self.remain as usize, temporary.len());
            self.source.read_exact(&mut temporary[..n]).await?;
            self.remain -= n as i64;
        }
        Ok(())
    }

    // Read data of the current message (spans continuation frames); io.EOF at end of message.
    pub async fn read_into(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let mut hdr = self.frame.ok_or_else(io_eof)?;
        while self.remain == 0 {
            hdr = self.next_continuation(hdr).await?;
        }
        let n = std::cmp::min(buffer.len() as i64, self.remain) as usize;
        if n == 0 {
            return Ok(0);
        }
        self.source.read_exact(&mut buffer[..n]).await?;
        if hdr.masked {
            ws::cipher(&mut buffer[..n], hdr.mask, self.mask_pos);
            self.mask_pos += n;
        }
        self.remain -= n as i64;
        Ok(n)
    }

    // The current frame is used up: io.EOF after the final one, else moves on to the next continuation frame
    // (handling control frames in between); returns the header of the frame now being read.
    async fn next_continuation(&mut self, hdr: ws::Header) -> std::io::Result<ws::Header> {
        if hdr.fin {
            return Err(io_eof());
        }
        // continuation
        let nh = ws::read_header(&mut self.source).await?;
        if nh.op_code.is_control() {
            self.handle_control(nh).await?;
            return Ok(hdr);
        }
        let next = ws::Header { op_code: hdr.op_code, ..nh };
        self.frame = Some(next);
        self.remain = nh.length;
        self.mask_pos = 0;
        Ok(next)
    }

    // ControlFrameHandler for a control frame header already read from Source.
    pub(crate) async fn handle_control(&mut self, hdr: ws::Header) -> std::io::Result<()> {
        let mut payload = read_payload(&mut self.source, hdr.length).await?;
        if hdr.masked {
            ws::cipher(&mut payload, hdr.mask, 0);
        }
        self.remain = 0;
        match hdr.op_code {
            ws::OP_PING => Self::answer_ping(self.on_intermediate.clone(), self.state, &mut payload).await,
            ws::OP_CLOSE => Err(Self::answer_close(self.on_intermediate.clone(), self.state, payload).await),
            _ => Ok(()),
        }
    }

    // Answers a ping with a pong of the same payload.
    async fn answer_ping(w: Option<ConnWriterRef<'_>>, state: ws::State, payload: &mut [u8]) -> std::io::Result<()> {
        let Some(w) = w else {
            return Ok(());
        };
        let mut w = w.lock().await;
        let mut out = Vec::new();
        write_frame(&mut out, state, ws::OP_PONG, payload);
        w.write_all(&out).await
    }

    // Echoes the close frame back and returns the error that ends the reader.
    async fn answer_close(w: Option<ConnWriterRef<'_>>, state: ws::State, mut payload: Vec<u8>) -> std::io::Error {
        let (code, reason) = close_reason(&payload);
        if let Some(w) = w {
            let mut w = w.lock().await;
            let mut out = Vec::new();
            write_frame(&mut out, state, ws::OP_CLOSE, &mut payload);
            let _ = w.write_all(&out).await;
        }
        std::io::Error::new(std::io::ErrorKind::ConnectionAborted, ClosedError { code: code, reason: reason })
    }
}

// frame (bytes) for state s
pub(crate) fn write_frame(out: &mut Vec<u8>, state: ws::State, op: ws::OpCode, payload: &mut [u8]) {
    let mut ww = WsWriter { tmp: [0u8; ws::MAX_HEADER_SIZE] };
    let frame = if state.client_side() { ws::mask_frame_in_place(ws::new_frame(op, true, payload)) } else { ws::new_frame(op, true, payload) };
    ww.write_frame(out, frame);
}

// readPayload reads exactly n bytes; the buffer grows with the bytes that arrive instead of being sized from the
// (peer-controlled) announced length.
pub(crate) async fn read_payload<R: tokio::io::AsyncRead + Unpin>(reader: &mut R, n: i64) -> std::io::Result<Vec<u8>> {
    let mut payload = Vec::with_capacity((n as usize).min(ws::MAX_PREALLOC));
    let got = reader.take(n as u64).read_to_end(&mut payload).await?;
    if got as i64 != n {
        return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
    }
    Ok(payload)
}

// ReadData reads the next data message from rw.
pub async fn read_data<RW: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(rw: &mut RW, state: ws::State) -> Result<(Vec<u8>, ws::OpCode)> {
    let mut data: Vec<u8> = Vec::new();
    let mut op = ws::OP_CONTINUATION;
    loop {
        let header = ws::read_header(rw).await?;
        let mut payload = read_payload(rw, header.length).await?;
        if header.masked {
            ws::cipher(&mut payload, header.mask, 0);
        }
        if header.op_code.is_control() {
            answer_control(rw, state, header.op_code, &mut payload).await?;
            continue;
        }
        if header.op_code != ws::OP_CONTINUATION {
            op = header.op_code;
        }
        data.extend_from_slice(&payload);
        if header.fin {
            return Ok((data, op));
        }
    }
}

// Answers a control frame read by ReadData: pongs a ping, fails on close.
async fn answer_control<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    state: ws::State,
    op: ws::OpCode,
    payload: &mut [u8],
) -> Result<()> {
    match op {
        ws::OP_PING => {
            let mut out = Vec::new();
            write_frame(&mut out, state, ws::OP_PONG, payload);
            writer.write_all(&out).await?;
        }
        ws::OP_CLOSE => {
            let (code, reason) = close_reason(payload);
            return Err(ClosedError { code: code, reason: reason }.into());
        }
        _ => {}
    }
    Ok(())
}

// The status code and the reason text of a close frame payload.
fn close_reason(payload: &[u8]) -> (u16, String) {
    let code = if payload.len() >= 2 { u16::from_be_bytes([payload[0], payload[1]]) } else { 1005 };
    let reason = if payload.len() > 2 { String::from_utf8_lossy(&payload[2..]).to_string() } else { String::new() };
    (code, reason)
}

// ReadClientData reads the next data message from a client (server side).
pub async fn read_client_data<RW: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(rw: &mut RW) -> Result<(Vec<u8>, ws::OpCode)> {
    read_data(rw, ws::STATE_SERVER_SIDE).await
}

// WriteMessage writes a single frame with payload p.
pub async fn write_message<W: tokio::io::AsyncWrite + Unpin>(writer: &mut W, state: ws::State, op: ws::OpCode, mut payload: Vec<u8>) -> Result<()> {
    let mut out = Vec::with_capacity(payload.len() + ws::MAX_HEADER_SIZE);
    write_frame(&mut out, state, op, &mut payload);
    writer.write_all(&out).await?;
    Ok(())
}
