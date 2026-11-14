//! PORT OF go-src/internal/event/target/kafka_scram_client_contrib.go (86 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use sha2::digest::DynDigest;
use sha2::Digest;

// sarama.SCRAMClient interface
// TODO(port): sarama types -> rdkafka (librdkafka does SCRAM natively); trait kept so the structure matches.
pub trait SCRAMClient: Send + Sync {
    fn Begin(&mut self, userName: &str, password: &str, authzID: &str) -> Result<()>;
    fn Step(&mut self, challenge: &str) -> Result<String>;
    fn Done(&self) -> bool;
}

// scram.HashGeneratorFcn
pub type HashGeneratorFcn = fn() -> Box<dyn DynDigest + Send + Sync>;

pub fn initScramClient(args: &KafkaArgs, config: &mut SaramaConfig) {
    match args.SASL.Mechanism.to_lowercase().as_str() {
        "sha512" => {
            config.Net.SASL.SCRAMClientGeneratorFunc = Some(Arc::new(|| -> Box<dyn SCRAMClient> {
                Box::new(XDGSCRAMClient { Client: None, ClientConversation: None, HashGeneratorFcn: KafkaSHA512 })
            }));
            config.Net.SASL.Mechanism = "SCRAM-SHA-512".to_string(); // sarama.SASLTypeSCRAMSHA512
        }
        "sha256" => {
            config.Net.SASL.SCRAMClientGeneratorFunc = Some(Arc::new(|| -> Box<dyn SCRAMClient> {
                Box::new(XDGSCRAMClient { Client: None, ClientConversation: None, HashGeneratorFcn: KafkaSHA256 })
            }));
            config.Net.SASL.Mechanism = "SCRAM-SHA-256".to_string(); // sarama.SASLTypeSCRAMSHA256
        }
        _ => {
            // default to PLAIN
            config.Net.SASL.Mechanism = "PLAIN".to_string(); // sarama.SASLTypePlaintext
        }
    }
}

fn kafkaSha256New() -> Box<dyn DynDigest + Send + Sync> {
    Box::new(sha2::Sha256::new())
}

fn kafkaSha512New() -> Box<dyn DynDigest + Send + Sync> {
    Box::new(sha2::Sha512::new())
}

// KafkaSHA256 is a function that returns a crypto/sha256 hasher and should be used
// to create Client objects configured for SHA-256 hashing.
pub static KafkaSHA256: HashGeneratorFcn = kafkaSha256New;

// KafkaSHA512 is a function that returns a crypto/sha512 hasher and should be used
// to create Client objects configured for SHA-512 hashing.
pub static KafkaSHA512: HashGeneratorFcn = kafkaSha512New;

// XDGSCRAMClient implements the client-side of an authentication
// conversation with a server.  A new conversation must be created for
// each authentication attempt.
pub struct XDGSCRAMClient {
    pub Client: Option<ScramClient>,                   // *scram.Client
    pub ClientConversation: Option<ScramConversation>, // *scram.ClientConversation
    pub HashGeneratorFcn: HashGeneratorFcn,
}

// ScramClient - github.com/xdg/scram Client: credentials (already SASLprep-normalized) + hash factory.
pub struct ScramClient {
    pub username: String,
    pub password: String,
    pub authzID: String,
    pub hashGen: HashGeneratorFcn,
}

// ScramConversation - github.com/xdg/scram ClientConversation (RFC 5802 / RFC 7677 client state machine).
pub struct ScramConversation {
    client: ScramClient,
    state: ScramState,
    nonce: String,
    gs2: String,
    clientFirstBare: String,
    authMessage: String,
    serverSig: Vec<u8>,
    valid: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ScramState {
    Start,
    FirstSent,
    FinalSent,
    Done,
}

fn scramHmac(h: HashGeneratorFcn, key: &[u8], msg: &[u8]) -> Vec<u8> {
    let block = if h().output_size() > 32 { 128 } else { 64 };
    let mut k = key.to_vec();
    if k.len() > block {
        let mut d = h();
        d.update(&k);
        k = d.finalize_reset().to_vec();
    }
    k.resize(block, 0);
    let mut inner = h();
    inner.update(&k.iter().map(|b| b ^ 0x36).collect::<Vec<u8>>());
    inner.update(msg);
    let ih = inner.finalize_reset();
    let mut outer = h();
    outer.update(&k.iter().map(|b| b ^ 0x5c).collect::<Vec<u8>>());
    outer.update(&ih);
    outer.finalize_reset().to_vec()
}

// Hi() of RFC 5802 (PBKDF2 with HMAC as PRF, one output block).
fn scramHi(h: HashGeneratorFcn, password: &[u8], salt: &[u8], iterations: u32) -> Vec<u8> {
    let mut s = salt.to_vec();
    s.extend_from_slice(&[0, 0, 0, 1]);
    let mut u = scramHmac(h, password, &s);
    let mut out = u.clone();
    for _ in 1..iterations {
        u = scramHmac(h, password, &u);
        for (o, x) in out.iter_mut().zip(u.iter()) {
            *o ^= *x;
        }
    }
    out
}

fn scramEscape(s: &str) -> String {
    s.replace('=', "=3D").replace(',', "=2C")
}

impl ScramConversation {
    fn newNonce() -> String {
        use base64::Engine;
        let mut b = [0u8; 24];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut b);
        base64::engine::general_purpose::STANDARD.encode(b)
    }

    // Step - moves the conversation forward; Done is set once the conversation completes or errors.
    pub fn Step(&mut self, challenge: &str) -> Result<String> {
        let r = self.step(challenge);
        if r.is_err() {
            self.state = ScramState::Done;
            self.valid = false;
        }
        r
    }

    fn step(&mut self, challenge: &str) -> Result<String> {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD;
        match self.state {
            ScramState::Start => {
                if self.nonce.is_empty() {
                    self.nonce = Self::newNonce();
                }
                self.gs2 = if self.client.authzID.is_empty() { "n,,".to_string() } else { format!("n,a={},", scramEscape(&self.client.authzID)) };
                self.clientFirstBare = format!("n={},r={}", scramEscape(&self.client.username), self.nonce);
                self.state = ScramState::FirstSent;
                Ok(format!("{}{}", self.gs2, self.clientFirstBare))
            }
            ScramState::FirstSent => {
                let (mut r, mut s, mut i) = (None, None, None);
                for part in challenge.split(',') {
                    if let Some(v) = part.strip_prefix("r=") {
                        r = Some(v.to_string());
                    } else if let Some(v) = part.strip_prefix("s=") {
                        s = Some(v.to_string());
                    } else if let Some(v) = part.strip_prefix("i=") {
                        i = Some(v.to_string());
                    } else if let Some(e) = part.strip_prefix("e=") {
                        return Err(anyhow!("scram: server error: {}", e));
                    }
                }
                let (r, s, i) = match (r, s, i) {
                    (Some(r), Some(s), Some(i)) => (r, s, i),
                    _ => return Err(anyhow!("scram: invalid server first message")),
                };
                if !r.starts_with(&self.nonce) || r.len() == self.nonce.len() {
                    return Err(anyhow!("scram: server nonce does not extend client nonce"));
                }
                let salt = b64.decode(&s).map_err(|e| anyhow!("scram: invalid salt: {}", e))?;
                let iters: u32 = i.parse().map_err(|_| anyhow!("scram: invalid iteration count"))?;
                if iters == 0 {
                    return Err(anyhow!("scram: invalid iteration count"));
                }
                let h = self.client.hashGen;
                let salted = scramHi(h, self.client.password.as_bytes(), &salt, iters);
                let clientKey = scramHmac(h, &salted, b"Client Key");
                let storedKey = {
                    let mut d = h();
                    d.update(&clientKey);
                    d.finalize_reset().to_vec()
                };
                let cfwp = format!("c={},r={}", b64.encode(self.gs2.as_bytes()), r);
                self.authMessage = format!("{},{},{}", self.clientFirstBare, challenge, cfwp);
                let clientSig = scramHmac(h, &storedKey, self.authMessage.as_bytes());
                let proof: Vec<u8> = clientKey.iter().zip(clientSig.iter()).map(|(a, b)| a ^ b).collect();
                let serverKey = scramHmac(h, &salted, b"Server Key");
                self.serverSig = scramHmac(h, &serverKey, self.authMessage.as_bytes());
                self.state = ScramState::FinalSent;
                Ok(format!("{},p={}", cfwp, b64.encode(proof)))
            }
            ScramState::FinalSent => {
                self.state = ScramState::Done;
                if let Some(e) = challenge.strip_prefix("e=") {
                    return Err(anyhow!("scram: server error: {}", e));
                }
                let v = challenge.strip_prefix("v=").ok_or_else(|| anyhow!("scram: invalid server final message"))?;
                let got = b64.decode(v).map_err(|e| anyhow!("scram: invalid server signature: {}", e))?;
                if got != self.serverSig {
                    return Err(anyhow!("scram: server signature mismatch"));
                }
                self.valid = true;
                Ok(String::new())
            }
            ScramState::Done => Err(anyhow!("scram: conversation already completed")),
        }
    }

    // Done - true if the conversation is completed or has errored.
    pub fn Done(&self) -> bool {
        self.state == ScramState::Done
    }

    // Valid - true if the conversation completed successfully (server signature verified).
    pub fn Valid(&self) -> bool {
        self.valid
    }
}

impl XDGSCRAMClient {
    // Begin constructs a SCRAM client component based on a given hash.Hash
    // factory receiver.  This constructor will normalize the username, password
    // and authzID via the SASLprep algorithm, as recommended by RFC-5802.  If
    // SASLprep fails, the method returns an error.
    pub fn Begin(&mut self, userName: &str, password: &str, authzID: &str) -> Result<()> {
        let prep = |s: &str| -> Result<String> { stringprep::saslprep(s).map(|c| c.into_owned()).map_err(|e| anyhow!("SASLprep failed: {}", e)) };
        let (u, p, a) = (prep(userName)?, prep(password)?, prep(authzID)?);
        self.Client = Some(ScramClient { username: u.clone(), password: p.clone(), authzID: a.clone(), hashGen: self.HashGeneratorFcn });
        self.ClientConversation = Some(ScramConversation {
            client: ScramClient { username: u, password: p, authzID: a, hashGen: self.HashGeneratorFcn },
            state: ScramState::Start,
            nonce: String::new(),
            gs2: String::new(),
            clientFirstBare: String::new(),
            authMessage: String::new(),
            serverSig: Vec::new(),
            valid: false,
        });
        Ok(())
    }

    // Step takes a string provided from a server (or just an empty string for the
    // very first conversation step) and attempts to move the authentication
    // conversation forward.  It returns a string to be sent to the server or an
    // error if the server message is invalid.  Calling Step after a conversation
    // completes is also an error.
    pub fn Step(&mut self, challenge: &str) -> Result<String> {
        match self.ClientConversation.as_mut() {
            Some(c) => c.Step(challenge),
            None => Err(anyhow!("scram: Begin was not called")),
        }
    }

    // Done returns true if the conversation is completed or has errored.
    pub fn Done(&self) -> bool {
        self.ClientConversation.as_ref().map(|c| c.Done()).unwrap_or(false)
    }
}

impl SCRAMClient for XDGSCRAMClient {
    fn Begin(&mut self, userName: &str, password: &str, authzID: &str) -> Result<()> {
        XDGSCRAMClient::Begin(self, userName, password, authzID)
    }
    fn Step(&mut self, challenge: &str) -> Result<String> {
        XDGSCRAMClient::Step(self, challenge)
    }
    fn Done(&self) -> bool {
        XDGSCRAMClient::Done(self)
    }
}

#[cfg(test)]
mod scram_tests {
    use super::*;

    // RFC 7677 section 3 example (SCRAM-SHA-256).
    #[test]
    fn rfc7677Sha256() {
        let mut c = XDGSCRAMClient { Client: None, ClientConversation: None, HashGeneratorFcn: KafkaSHA256 };
        c.Begin("user", "pencil", "").unwrap();
        c.ClientConversation.as_mut().unwrap().nonce = "rOprNGfwEbeRWgbNEkqO".to_string();
        assert_eq!(c.Step("").unwrap(), "n,,n=user,r=rOprNGfwEbeRWgbNEkqO");
        let fin = c.Step("r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096").unwrap();
        assert_eq!(fin, "c=biws,r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,p=dHzbZapWIk4jUhN+Ute9ytag9zjfMHgsqmmiz7AndVQ=");
        assert!(!c.Done());
        c.Step("v=6rriTRBi23WpRR/wtup+mMhUZUn/dB5nLTJRsjl95G4=").unwrap();
        assert!(c.Done() && c.ClientConversation.as_ref().unwrap().Valid());
        assert!(c.Step("").is_err());
    }

    #[test]
    fn badServerSignature() {
        let mut c = XDGSCRAMClient { Client: None, ClientConversation: None, HashGeneratorFcn: KafkaSHA512 };
        c.Begin("user", "pencil", "").unwrap();
        c.Step("").unwrap();
        let nonce = c.ClientConversation.as_ref().unwrap().nonce.clone();
        c.Step(&format!("r={}xyz,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=10", nonce)).unwrap();
        assert!(c.Step("v=AAAA").is_err());
        assert!(c.Done() && !c.ClientConversation.as_ref().unwrap().Valid());
    }
}
