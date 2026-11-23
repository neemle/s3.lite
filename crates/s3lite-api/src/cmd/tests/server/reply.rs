
/// What a call got back: status and the whole body.
pub(crate) struct Reply {
    pub status: u16,
    pub body: bytes::Bytes,
}

impl Reply {
pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| panic!("not JSON ({error}): {}", self.text()))
    }
}
