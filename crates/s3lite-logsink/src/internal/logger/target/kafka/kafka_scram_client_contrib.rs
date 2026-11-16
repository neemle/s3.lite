//! PORT OF go-src/internal/logger/target/kafka/kafka_scram_client_contrib.go (87 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::sarama;
use rsasl::prelude::{Mechname, SASLClient, SASLConfig, Session, State};

pub fn initScramClient(cfg: &Config, config: &mut sarama::Config) {
    match cfg.SASL.Mechanism.to_lowercase().as_str() {
        "sha512" => {
            config.Net.SASL.SCRAMClientGeneratorFunc = Some(Box::new(|| -> Box<dyn sarama::SCRAMClient> {
                Box::new(XDGSCRAMClient::new(SCRAM_SHA_512))
            }));
            config.Net.SASL.Mechanism = sarama::SASLMechanism(sarama::SASLTypeSCRAMSHA512.to_string());
        }
        "sha256" => {
            config.Net.SASL.SCRAMClientGeneratorFunc = Some(Box::new(|| -> Box<dyn sarama::SCRAMClient> {
                Box::new(XDGSCRAMClient::new(SCRAM_SHA_256))
            }));
            config.Net.SASL.Mechanism = sarama::SASLMechanism(sarama::SASLTypeSCRAMSHA256.to_string());
        }
        _ => {
            // default to PLAIN
            config.Net.SASL.Mechanism = sarama::SASLMechanism(sarama::SASLTypePlaintext.to_string());
        }
    }
}

const SCRAM_SHA_256: &[u8] = b"SCRAM-SHA-256";
const SCRAM_SHA_512: &[u8] = b"SCRAM-SHA-512";

/// XDGSCRAMClient is the client side of one SCRAM authentication conversation (RFC 5802 / 7677), on top of `rsasl`.
/// A new client must be created for each authentication attempt.
pub struct XDGSCRAMClient {
    mechanism: &'static [u8],
    session: Option<Session>,
    done: bool,
}

impl XDGSCRAMClient {
    pub fn new(mechanism: &'static [u8]) -> XDGSCRAMClient {
        XDGSCRAMClient { mechanism, session: None, done: false }
    }

    /// Begin constructs the SCRAM conversation for the user name, the password and the optional authorization id.
    pub fn Begin(&mut self, userName: &str, password: &str, authzID: &str) -> Result<()> {
        let authz = Some(authzID.to_string()).filter(|a| !a.is_empty());
        let config = SASLConfig::with_credentials(authz, userName.to_string(), password.to_string())?;
        let mech = Mechname::parse(self.mechanism)?;
        self.session = Some(SASLClient::new(config).start_suggested(&[mech])?);
        self.done = false;
        Ok(())
    }

    /// Step takes the message of the server (empty for the first step) and returns the message for the server.
    pub fn Step(&mut self, challenge: &str) -> Result<String> {
        let session = self.session.as_mut().ok_or_else(|| anyhow!("scram: Step before Begin"))?;
        let input = if challenge.is_empty() { None } else { Some(challenge.as_bytes()) };
        let mut out = std::io::Cursor::new(Vec::new());
        if let State::Finished(_) = session.step(input, &mut out)? {
            self.done = true;
        }
        Ok(String::from_utf8(out.into_inner())?)
    }

    /// Done returns true if the conversation is completed.
    pub fn Done(&self) -> bool {
        self.done
    }
}

impl sarama::SCRAMClient for XDGSCRAMClient {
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
mod tests {
    use super::*;

    #[test]
    fn both_mechanisms_start_with_the_gs2_header_and_the_user_name() {
        for mech in [SCRAM_SHA_256, SCRAM_SHA_512] {
            let mut c = XDGSCRAMClient::new(mech);
            c.Begin("us=er,x", "pencil", "").unwrap();
            let first = c.Step("").unwrap();
            assert!(first.starts_with("n,,n=us=3Der=2Cx,r="), "{first}");
            assert!(!c.Done());
            assert!(c.Step("not a server-first message").is_err());
        }
    }

    #[test]
    fn a_step_before_begin_is_an_error() {
        assert!(XDGSCRAMClient::new(SCRAM_SHA_256).Step("").is_err());
    }
}
