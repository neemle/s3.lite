//! vendor shim `scram` (owner: G4) -- stand-in for github.com/xdg-go/scram (client side only, real logic).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use base64::Engine as _;
use digest::DynDigest;
use rand::RngCore;

/// HashGeneratorFcn abstracts a factory function that returns a hash.Hash
/// value to be used for SCRAM operations.  Generally, one would use the
/// provided package functions, `scram.SHA1`, `scram.SHA256`, etc. for the
/// most common algorithms.
///
/// NOTE(port): in Go this is `func() hash.Hash` and callers assign `sha256.New`
/// directly; Rust cannot coerce differently-typed constructors, so wrap them:
/// `HashGeneratorFcn(|| Box::new(sha2::Sha256::default()))`.
#[derive(Clone, Copy)]
pub struct HashGeneratorFcn(pub fn() -> Box<dyn DynDigest>);

fn sha1_new() -> Box<dyn DynDigest> {
    Box::new(sha1::Sha1::default())
}
fn sha256_new() -> Box<dyn DynDigest> {
    Box::new(sha2::Sha256::default())
}
fn sha512_new() -> Box<dyn DynDigest> {
    Box::new(sha2::Sha512::default())
}

/// SHA1 is a function that returns a crypto/sha1 hasher and should be used
/// to create Client objects configured for SHA-1 hashing.
pub static SHA1: HashGeneratorFcn = HashGeneratorFcn(sha1_new);

/// SHA256 is a function that returns a crypto/sha256 hasher and should be used
/// to create Client objects configured for SHA-256 hashing.
pub static SHA256: HashGeneratorFcn = HashGeneratorFcn(sha256_new);

/// SHA512 is a function that returns a crypto/sha512 hasher and should be used
/// to create Client objects configured for SHA-512 hashing.
pub static SHA512: HashGeneratorFcn = HashGeneratorFcn(sha512_new);

impl HashGeneratorFcn {
    /// New builds a hasher.
    pub fn New(&self) -> Box<dyn DynDigest> {
        (self.0)()
    }

    /// NewClient constructs a SCRAM client component based on a given hash.Hash
    /// factory receiver.  This constructor will normalize the username, password
    /// and authzID via the SASLprep algorithm, as recommended by RFC-5802.  If
    /// SASLprep fails, the method returns an error.
    pub fn NewClient(&self, username: &str, password: &str, authzID: &str) -> Result<Client> {
        // TODO(port): SASLprep (RFC 4013) normalization -- values pass through unchanged
        Ok(Client {
            hashGen: *self,
            username: username.to_string(),
            password: password.to_string(),
            authzID: authzID.to_string(),
        })
    }
}

/// Client implements the client side of SCRAM authentication.  It provides
/// a factory method to create conversation controllers that do the work of
/// authenticating with a server.
#[derive(Clone)]
pub struct Client {
    pub hashGen: HashGeneratorFcn,
    pub username: String,
    pub password: String,
    pub authzID: String,
}

impl Client {
    /// NewConversation constructs a client conversation object representing a
    /// single authentication attempt with a server.
    pub fn NewConversation(&self) -> ClientConversation {
        ClientConversation {
            client: self.clone(),
            state: csState::Start,
            nonce: String::new(),
            gs2: String::new(),
            clientFirstBare: String::new(),
            fullNonce: String::new(),
            serverSig: Vec::new(),
            valid: false,
            done: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum csState {
    Start,
    ServerFirst,
    ServerFinal,
    Done,
}

/// ClientConversation implements the client-side of an authentication
/// conversation with a server.  A new conversation must be created for
/// each authentication attempt.
pub struct ClientConversation {
    client: Client,
    state: csState,
    nonce: String,
    gs2: String,
    clientFirstBare: String,
    fullNonce: String,
    serverSig: Vec<u8>,
    valid: bool,
    done: bool,
}

fn escapeName(s: &str) -> String {
    s.replace('=', "=3D").replace(',', "=2C")
}

fn digestOf(h: &HashGeneratorFcn, data: &[u8]) -> Vec<u8> {
    let mut d = h.New();
    d.update(data);
    d.finalize_reset().to_vec()
}

fn hmacOf(h: &HashGeneratorFcn, key: &[u8], msg: &[u8]) -> Vec<u8> {
    let probe = h.New();
    let blockSize = if probe.output_size() > 32 { 128 } else { 64 };
    let mut k = key.to_vec();
    if k.len() > blockSize {
        k = digestOf(h, &k);
    }
    k.resize(blockSize, 0);
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let mut inner = h.New();
    inner.update(&ipad);
    inner.update(msg);
    let innerSum = inner.finalize_reset().to_vec();
    let mut outer = h.New();
    outer.update(&opad);
    outer.update(&innerSum);
    outer.finalize_reset().to_vec()
}

/// Hi is the PBKDF2 (HMAC) based function from RFC 5802.
fn hi(h: &HashGeneratorFcn, password: &[u8], salt: &[u8], iterations: u32) -> Vec<u8> {
    let mut s = salt.to_vec();
    s.extend_from_slice(&[0, 0, 0, 1]);
    let mut u = hmacOf(h, password, &s);
    let mut result = u.clone();
    for _ in 1..iterations {
        u = hmacOf(h, password, &u);
        for (r, b) in result.iter_mut().zip(u.iter()) {
            *r ^= b;
        }
    }
    result
}

impl ClientConversation {
    /// Step takes a string provided from a server (or just an empty string for the
    /// very first conversation step) and attempts to move the authentication
    /// conversation forward.  It returns a string to be sent to the server or an
    /// error if the server message is invalid.  Calling Step after a conversation
    /// completes is also an error.
    pub fn Step(&mut self, challenge: &str) -> Result<String> {
        let r = self.step(challenge);
        if r.is_err() {
            self.done = true;
            self.valid = false;
            self.state = csState::Done;
        }
        r
    }

    fn step(&mut self, challenge: &str) -> Result<String> {
        let b64 = base64::engine::general_purpose::STANDARD;
        match self.state {
            csState::Start => {
                let mut raw = [0u8; 24];
                rand::thread_rng().fill_bytes(&mut raw);
                self.nonce = b64.encode(raw);
                let mut gs2 = String::from("n,");
                if self.client.authzID != "" {
                    gs2.push_str(&format!("a={}", escapeName(&self.client.authzID)));
                }
                gs2.push(',');
                self.gs2 = gs2;
                self.clientFirstBare = format!("n={},r={}", escapeName(&self.client.username), self.nonce);
                self.state = csState::ServerFirst;
                Ok(format!("{}{}", self.gs2, self.clientFirstBare))
            }
            csState::ServerFirst => {
                let (mut r, mut s, mut i) = (None, None, None);
                for part in challenge.split(',') {
                    if let Some(v) = part.strip_prefix("r=") {
                        r = Some(v.to_string());
                    } else if let Some(v) = part.strip_prefix("s=") {
                        s = Some(v.to_string());
                    } else if let Some(v) = part.strip_prefix("i=") {
                        i = Some(v.to_string());
                    } else if let Some(v) = part.strip_prefix("e=") {
                        return Err(anyhow!("server error: {}", v));
                    }
                }
                let (r, s, i) = match (r, s, i) {
                    (Some(r), Some(s), Some(i)) => (r, s, i),
                    _ => return Err(anyhow!("Invalid server first message")),
                };
                if !r.starts_with(&self.nonce) {
                    return Err(anyhow!("Server nonce did not extend client nonce"));
                }
                let salt = b64.decode(s.as_bytes()).map_err(|_| anyhow!("Invalid server first message (salt)"))?;
                let iter: u32 = i.parse().map_err(|_| anyhow!("Invalid server first message (iteration count)"))?;
                self.fullNonce = r.clone();

                let h = self.client.hashGen;
                let salted = hi(&h, self.client.password.as_bytes(), &salt, iter);
                let clientKey = hmacOf(&h, &salted, b"Client Key");
                let storedKey = digestOf(&h, &clientKey);
                let clientFinalNoProof = format!("c={},r={}", b64.encode(self.gs2.as_bytes()), r);
                let authMessage = format!("{},{},{}", self.clientFirstBare, challenge, clientFinalNoProof);
                let clientSig = hmacOf(&h, &storedKey, authMessage.as_bytes());
                let proof: Vec<u8> = clientKey.iter().zip(clientSig.iter()).map(|(a, b)| a ^ b).collect();
                let serverKey = hmacOf(&h, &salted, b"Server Key");
                self.serverSig = hmacOf(&h, &serverKey, authMessage.as_bytes());
                self.state = csState::ServerFinal;
                Ok(format!("{},p={}", clientFinalNoProof, b64.encode(proof)))
            }
            csState::ServerFinal => {
                self.state = csState::Done;
                self.done = true;
                if let Some(e) = challenge.strip_prefix("e=") {
                    return Err(anyhow!("server error: {}", e));
                }
                let v = challenge.strip_prefix("v=").ok_or_else(|| anyhow!("Invalid server final message"))?;
                let sig = b64.decode(v.as_bytes()).map_err(|_| anyhow!("Invalid server final message"))?;
                if sig != self.serverSig {
                    return Err(anyhow!("Server validation failed"));
                }
                self.valid = true;
                Ok(String::new())
            }
            csState::Done => Err(anyhow!("Conversation already completed")),
        }
    }

    /// Done returns true if the conversation is completed or has errored.
    pub fn Done(&self) -> bool {
        self.done
    }

    /// Valid returns true if the conversation successfully authenticated with the
    /// server, including counter-validation that the server actually has the
    /// user's stored credentials.
    pub fn Valid(&self) -> bool {
        self.valid
    }
}
