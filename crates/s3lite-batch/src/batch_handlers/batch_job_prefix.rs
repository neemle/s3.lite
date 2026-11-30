use serde::{Deserialize, Serialize};

// BatchJobPrefix - to support prefix field yaml unmarshalling with string or slice of strings
#[derive(Debug, Clone, Default, Serialize)]
pub struct BatchJobPrefix(pub Vec<String>);

impl BatchJobPrefix {
// The prefix(es) as a slice
    pub fn prefixes(&self) -> Vec<String> {
        self.0.clone()
    }
}

// serde glue standing in for yaml.Unmarshaler: string or slice of strings
impl<'de> Deserialize<'de> for BatchJobPrefix {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Many(Vec<String>),
            One(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Many(prefixes) => Ok(BatchJobPrefix(prefixes)),
            Raw::One(prefix) => Ok(BatchJobPrefix(vec![prefix])),
        }
    }
}

#[cfg(test)]
#[path = "batch_job_prefix_tests.rs"]
mod batch_job_prefix_tests;
