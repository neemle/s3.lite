use serde::{Deserialize, Serialize};
use crate::internal::grid::handlers::SubHandlerID;
use crate::internal::grid::manager::AuthFn;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, put_byte_buffer};
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::SystemTime;
use crate::internal::grid::msg::op::Op;
use crate::internal::grid::msg::flags::Flags;

// OpConnect is a connect request.
pub const OP_CONNECT: Op = Op(1);

// OpConnectResponse is a response to a connect request.
pub const OP_CONNECT_RESPONSE: Op = Op(2);

// OpPing is a ping request.
// If a mux id is specified that mux is pinged.
// Clients send ping requests.
pub const OP_PING: Op = Op(3);

// OpPong is a OpPing response returned by the server.
pub const OP_PONG: Op = Op(4);

// OpConnectMux will connect a new mux with optional payload.
pub const OP_CONNECT_MUX: Op = Op(5);

// OpMuxConnectError is an  error while connecting a mux.
pub const OP_MUX_CONNECT_ERROR: Op = Op(6);

// OpDisconnectClientMux instructs a client to disconnect a mux
pub const OP_DISCONNECT_CLIENT_MUX: Op = Op(7);

// OpDisconnectServerMux instructs a server to disconnect (cancel) a server mux
pub const OP_DISCONNECT_SERVER_MUX: Op = Op(8);

// OpMuxClientMsg contains a message to a client Mux
pub const OP_MUX_CLIENT_MSG: Op = Op(9);

// OpMuxServerMsg contains a message to a server Mux
pub const OP_MUX_SERVER_MSG: Op = Op(10);

// OpUnblockSrvMux contains a message that a server mux is unblocked with one.
// Only Stateful streams has flow control.
pub const OP_UNBLOCK_SRV_MUX: Op = Op(11);

// OpUnblockClMux contains a message that a client mux is unblocked with one.
// Only Stateful streams has flow control.
pub const OP_UNBLOCK_CL_MUX: Op = Op(12);

// OpAckMux acknowledges a mux was created.
pub const OP_ACK_MUX: Op = Op(13);

// OpRequest is a single request + response.
// MuxID is returned in response.
pub const OP_REQUEST: Op = Op(14);

// OpResponse is a response to a single request.
// FlagPayloadIsErr is used to signify that the payload is a string error converted to byte slice.
// When a response is received, the mux is already removed from the remote.
pub const OP_RESPONSE: Op = Op(15);

// OpDisconnect instructs that remote wants to disconnect
pub const OP_DISCONNECT: Op = Op(16);

// OpMerged is several operations merged into one.
pub const OP_MERGED: Op = Op(17);

// FlagCRCxxh3 indicates that, the lower 32 bits of xxhash3 of the serialized
// message will be sent after the serialized message as little endian.
pub const FLAG_CR_CXXH3: Flags = Flags(1 << 0);

// FlagEOF the stream (either direction) is at EOF.
pub const FLAG_EOF: Flags = Flags(1 << 1);

// FlagStateless indicates the message is stateless.
// This will retain clients across reconnections or
// if sequence numbers are unexpected.
pub const FLAG_STATELESS: Flags = Flags(1 << 2);

// FlagPayloadIsErr can be used by individual ops to signify that
// The payload is a string error converted to byte slice.
pub const FLAG_PAYLOAD_IS_ERR: Flags = Flags(1 << 3);

// FlagPayloadIsZero means that payload is 0-length slice and not nil.
pub const FLAG_PAYLOAD_IS_ZERO: Flags = Flags(1 << 4);

// FlagSubroute indicates that the message has subroute.
// Subroute will be 32 bytes long and added before any CRC.
pub const FLAG_SUBROUTE: Flags = Flags(1 << 5);
