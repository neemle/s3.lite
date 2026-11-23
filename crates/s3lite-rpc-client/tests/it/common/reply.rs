
/// The answer of the fake peer.
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
pub fn ok(body: &[u8]) -> Reply {
        Reply {
            status: 200,
            body: body.to_vec(),
        }
    }

pub fn status(status: u16, body: &str) -> Reply {
        Reply {
            status,
            body: body.as_bytes().to_vec(),
        }
    }
}
