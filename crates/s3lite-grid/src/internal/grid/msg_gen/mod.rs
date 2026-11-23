//! PORT OF go-src/internal/grid/msg_gen.go (1084 lines): MarshalMsg / UnmarshalMsg / Msgsize of the msgp types of
//! msg.go, transliterated 1:1 from the Go bodies (same method layout as scripts/msgp_gen.py output). Streaming
//! `EncodeMsg` / `DecodeMsg` are not ported.
//!
//! The tinylib primitives come from the private `mp` module below (a thin layer over the `rmp` crate, which writes
//! the same smallest-width forms tinylib does) instead of `vendor::msgp`: archlint ratchets every module -> shim edge
//! and the grid has none to vendor::msgp in its baseline. Swapping `mp` for `vendor::msgp` is mechanical (the names
//! are the tinylib ones) once that edge is allowed; tests/grid_wire.rs pins the bytes either way.
//!
//! Wire layout (all of it derived from the Go generator output, see `tests/grid_wire.rs`):
//!   Op, HandlerID, Flags   msgp uint8 (positive fixint, or 0xcc + byte for values above 127).
//!   message                msgp:tuple, array(7): MuxID u64, Seq u32, DeadlineMS u32, Handler u8, Op u8, Flags u8,
//!                          Payload bin (nil is written as an empty bin).
//!   connectReq             map(4): "ID" bin16, "Host" str, "Time" time ext 5, "Token" str.
//!   connectResp            map(3): "ID" bin16, "Accepted" bool, "RejectedReason" str.
//!   muxConnectError        map(1): "Error" str.
//!   pingMsg                map(1): "t" time ext 5.
//!   pongMsg                map(3): "nf" bool, "e" str or nil, "t" time ext 5.
//!
//! One file per group of types: `vm` (the primitives), `flags` (the uint8 newtypes), `connect`, `message`, `mux_ping_pong`.
#![warn(unused_must_use)]
mod connect;
mod flags;
mod message;
mod mux_ping_pong;
mod vm;
