//! PORT OF go-src/internal/logger/target/kafka/kafka_scram_client_contrib.go (87 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::sarama;
use crate::vendor::scram;
use crate::vendor::crypto_sha512 as sha512;
use crate::internal::hash::sha256;

pub fn initScramClient(cfg: &Config, config: &mut sarama::Config) {
    match cfg.SASL.Mechanism.to_lowercase().as_str() {
        "sha512" => {
            config.Net.SASL.SCRAMClientGeneratorFunc = Some(Box::new(|| -> Box<dyn sarama::SCRAMClient> {
                Box::new(XDGSCRAMClient { Client: None, ClientConversation: None, HashGeneratorFcn: KafkaSHA512 })
            }));
            config.Net.SASL.Mechanism = sarama::SASLMechanism(sarama::SASLTypeSCRAMSHA512.to_string());
        }
        "sha256" => {
            config.Net.SASL.SCRAMClientGeneratorFunc = Some(Box::new(|| -> Box<dyn sarama::SCRAMClient> {
                Box::new(XDGSCRAMClient { Client: None, ClientConversation: None, HashGeneratorFcn: KafkaSHA256 })
            }));
            config.Net.SASL.Mechanism = sarama::SASLMechanism(sarama::SASLTypeSCRAMSHA256.to_string());
        }
        _ => {
            // default to PLAIN
            config.Net.SASL.Mechanism = sarama::SASLMechanism(sarama::SASLTypePlaintext.to_string());
        }
    }
}

// KafkaSHA256 is a function that returns a crypto/sha256 hasher and should be used
// to create Client objects configured for SHA-256 hashing.
pub static KafkaSHA256: scram::HashGeneratorFcn = scram::HashGeneratorFcn(|| Box::new(<sha2::Sha256 as Default>::default()));

// KafkaSHA512 is a function that returns a crypto/sha512 hasher and should be used
// to create Client objects configured for SHA-512 hashing.
pub static KafkaSHA512: scram::HashGeneratorFcn = scram::HashGeneratorFcn(|| Box::new(<sha2::Sha512 as Default>::default()));

// XDGSCRAMClient implements the client-side of an authentication
// conversation with a server.  A new conversation must be created for
// each authentication attempt.
pub struct XDGSCRAMClient {
    pub Client: Option<scram::Client>,
    pub ClientConversation: Option<scram::ClientConversation>,
    pub HashGeneratorFcn: scram::HashGeneratorFcn,
}

impl XDGSCRAMClient {
    // Begin constructs a SCRAM client component based on a given hash.Hash
    // factory receiver.  This constructor will normalize the username, password
    // and authzID via the SASLprep algorithm, as recommended by RFC-5802.  If
    // SASLprep fails, the method returns an error.
    pub fn Begin(&mut self, userName: &str, password: &str, authzID: &str) -> Result<()> {
        let client = scram::HashGeneratorFcn::NewClient(&self.HashGeneratorFcn, userName, password, authzID)?;
        self.ClientConversation = Some(client.NewConversation());
        self.Client = Some(client);
        Ok(())
    }

    // Step takes a string provided from a server (or just an empty string for the
    // very first conversation step) and attempts to move the authentication
    // conversation forward.  It returns a string to be sent to the server or an
    // error if the server message is invalid.  Calling Step after a conversation
    // completes is also an error.
    pub fn Step(&mut self, challenge: &str) -> Result<String> {
        let response = self.ClientConversation.as_mut().unwrap().Step(challenge)?;
        Ok(response)
    }

    // Done returns true if the conversation is completed or has errored.
    pub fn Done(&self) -> bool {
        self.ClientConversation.as_ref().unwrap().Done()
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
