#![warn(unused_must_use)]
use crate::internal::grid::msg::{
    OP_ACK_MUX, OP_CONNECT, OP_CONNECT_MUX, OP_CONNECT_RESPONSE, OP_DISCONNECT,
    OP_DISCONNECT_CLIENT_MUX, OP_DISCONNECT_SERVER_MUX, OP_MERGED, OP_MUX_CLIENT_MSG,
    OP_MUX_CONNECT_ERROR, OP_MUX_SERVER_MSG, OP_PING, OP_PONG, OP_REQUEST, OP_RESPONSE,
    OP_UNBLOCK_CL_MUX, OP_UNBLOCK_SRV_MUX, Op,
};

// func _() { // An "invalid array index" compiler error signifies that the constant values have changed.
// Re-run the stringer command to generate them again.
const _: () = {
    // var x [1]struct{}
    assert!(OP_CONNECT.0 == 1);
    assert!(OP_CONNECT_RESPONSE.0 == 2);
    assert!(OP_PING.0 == 3);
    assert!(OP_PONG.0 == 4);
    assert!(OP_CONNECT_MUX.0 == 5);
    assert!(OP_MUX_CONNECT_ERROR.0 == 6);
    assert!(OP_DISCONNECT_CLIENT_MUX.0 == 7);
    assert!(OP_DISCONNECT_SERVER_MUX.0 == 8);
    assert!(OP_MUX_CLIENT_MSG.0 == 9);
    assert!(OP_MUX_SERVER_MSG.0 == 10);
    assert!(OP_UNBLOCK_SRV_MUX.0 == 11);
    assert!(OP_UNBLOCK_CL_MUX.0 == 12);
    assert!(OP_ACK_MUX.0 == 13);
    assert!(OP_REQUEST.0 == 14);
    assert!(OP_RESPONSE.0 == 15);
    assert!(OP_DISCONNECT.0 == 16);
    assert!(OP_MERGED.0 == 17);
};

pub(crate) const _OP_NAME: &str = "ConnectConnectResponsePingPongConnectMuxMuxConnectErrorDisconnectClientMuxDisconnectServerMuxMuxClientMsgMuxServerMsgUnblockSrvMuxUnblockClMuxAckMuxRequestResponseDisconnectMerged";

pub(crate) static _OP_INDEX: [u8; 18] = [0, 7, 22, 26, 30, 40, 55, 74, 93, 105, 117, 130, 142, 148, 155, 163, 173, 179];

impl Op {
    pub fn string(&self) -> String {
        let i = self.0;
        let index = (i as i64) - 1;
        if i < 1 || index as usize >= _OP_INDEX.len() - 1 {
            return format!("{}{}{}", "Op(", i as i64, ")");
        }
        _OP_NAME[_OP_INDEX[index as usize] as usize.._OP_INDEX[index as usize + 1] as usize].to_string()
    }
}

impl std::fmt::Display for Op {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}
