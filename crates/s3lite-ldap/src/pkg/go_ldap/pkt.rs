use crate::pkg::go_ldap::decode_enc::{concat, tlv};

// A constructed BER element under construction: identifier octet and children.
#[derive(Clone)]
pub(super) struct Pkt {
    pub(super) id: u8,
    pub(super) kids: Vec<Vec<u8>>,
}

impl Pkt {
pub(super) fn ctx(tag: u8) -> Pkt {
        Pkt { id: 0xa0 | tag, kids: Vec::new() }
    }

pub(super) fn encode(&self) -> Vec<u8> {
        tlv(self.id, &concat(&self.kids))
    }
}
