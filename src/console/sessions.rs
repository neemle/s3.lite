//! In-memory console session store: opaque random token -> logged-in identity, with expiry.
use super::iam_port::Identity;
use parking_lot::Mutex;
use rand::RngCore;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// SESSION_TTL is how long a console login stays valid.
pub const SESSION_TTL: Duration = Duration::from_secs(12 * 3600);

struct Session {
    who: Identity,
    expires: Instant,
}

pub struct SessionStore {
    ttl: Duration,
    sessions: Mutex<HashMap<String, Session>>,
}

fn new_token() -> String {
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    hex::encode(raw)
}

impl SessionStore {
    pub fn new(ttl: Duration) -> SessionStore {
        SessionStore { ttl, sessions: Mutex::new(HashMap::new()) }
    }

    pub fn ttl(&self) -> Duration {
        self.ttl
    }

    /// create registers a session for the identity and returns its token.
    pub fn create(&self, who: &Identity) -> String {
        let token = new_token();
        let now = Instant::now();
        let mut map = self.sessions.lock();
        map.retain(|_, s| s.expires > now);
        map.insert(token.clone(), Session { who: who.clone(), expires: now + self.ttl });
        token
    }

    /// identity returns the logged-in identity of a live token.
    pub fn identity(&self, token: &str) -> Option<Identity> {
        let map = self.sessions.lock();
        let s = map.get(token)?;
        if s.expires > Instant::now() { Some(s.who.clone()) } else { None }
    }

    pub fn remove(&self, token: &str) {
        self.sessions.lock().remove(token);
    }
}
