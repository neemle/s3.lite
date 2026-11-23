use crate::internal::grid::connection::encode_frame::encode_frame_length;
use crate::internal::grid::connection::ws;

// wsWriter writes websocket messages.
pub(crate) struct WsWriter {
    pub tmp: [u8; ws::MAX_HEADER_SIZE],
}

impl WsWriter {
// writeMessage writes a message to w without allocations.
    pub fn write_message(&mut self, w: &mut Vec<u8>, state: ws::State, op: ws::OpCode, frame_payload: &mut [u8]) {
        let fin = true;
        let frame: ws::Frame;
        if state.client_side() {
            // We do not need to copy the payload, since we own it.
            let payload = frame_payload;

            let f = ws::new_frame(op, fin, payload);
            frame = ws::mask_frame_in_place(f);
        } else {
            frame = ws::new_frame(op, fin, frame_payload);
        }

        self.write_frame(w, frame);
    }

// writeFrame writes frame binary representation into w.
    pub(crate) fn write_frame(&mut self, w: &mut Vec<u8>, f: ws::Frame) {
        const BIT0: u8 = 0x80;

        let bytes = &mut self.tmp[..];
        bytes.fill(0); // (Go keeps tmp between calls; header bytes are always fully re-assigned below)
        if f.header.fin {
            bytes[0] |= BIT0;
        }
        bytes[0] |= f.header.rsv << 4;
        bytes[0] |= f.header.op_code.0;

        let mut n = encode_frame_length(bytes, f.header.length);

        if f.header.masked {
            bytes[1] |= BIT0;
            bytes[n..n + 4].copy_from_slice(&f.header.mask);
            n += 4;
        }

        w.extend_from_slice(&bytes[..n]);

        w.extend_from_slice(f.payload);
    }
}
