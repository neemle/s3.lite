//! PORT OF go-src/cmd/batch-job-common-types.go (290 lines)
#![warn(unused_must_use)]
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::pkg::wildcard;
use crate::domain::kernel::units;

//go:generate msgp -file $GOFILE
//msgp:ignore BatchJobYamlErr

// BatchJobYamlErr can be used to return yaml validation errors with line,
// column information guiding user to fix syntax errors
#[derive(Debug, Clone, Default)]
pub struct BatchJobYamlErr {
    pub line: i64,
    pub col: i64,
    pub msg: String,
}

impl BatchJobYamlErr {

    // Error implements Error interface
    pub fn error(&self) -> String {
        format!("{}\n Hint: error near line: {}, col: {}", self.msg, self.line, self.col)
    }
}

impl std::fmt::Display for BatchJobYamlErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for BatchJobYamlErr {}

// BatchJobKV is a key-value data type which supports wildcard matching
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BatchJobKV {
    #[serde(skip)]
    pub line: i64,
    #[serde(skip)]
    pub col: i64,
    #[serde(rename = "key", default)]
    pub key: String,
    #[serde(rename = "value", default)]
    pub value: String,
}

impl BatchJobKV {
    // Validate returns an error if key is empty
    pub fn ensure_valid(&self) -> Result<()> {
        if self.key == "" {
            return Err(BatchJobYamlErr {
                line: self.line,
                col: self.col,
                msg: "key can't be empty".to_string(),
            }
            .into());
        }
        Ok(())
    }

    // Empty indicates if kv is not set
    pub fn empty(&self) -> bool {
        self.key == "" && self.value == ""
    }

    // Match matches input kv with kv, value will be wildcard matched depending on the user input
    pub fn match_(&self, ikv: &BatchJobKV) -> bool {
        if self.empty() {
            return true;
        }
        if self.key.to_lowercase() == ikv.key.to_lowercase() {
            return wildcard::match_(&self.value, &ikv.value);
        }
        false
    }
}

// BatchJobNotification stores notification endpoint and token information.
// Used by batch jobs to notify of their status.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BatchJobNotification {
    #[serde(skip)]
    pub line: i64,
    #[serde(skip)]
    pub col: i64,
    #[serde(rename = "endpoint", default)]
    pub endpoint: String,
    #[serde(rename = "token", default)]
    pub token: String,
}

/// serde helper of a Go `time.Duration` field: yaml.v3 accepts a duration string ("1s", "250ms", "1h30m") as well as a plain
/// integer (nanoseconds); JSON carries the integer.
pub mod go_duration_ns {
    use serde::{Deserialize, Deserializer, Serializer};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Int(i64),
        Float(f64),
        Str(String),
        Null(()),
    }

    pub fn serialize<S: Serializer>(value: &i64, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_i64(*value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<i64, D::Error> {
        match Raw::deserialize(deserializer)? {
            Raw::Int(i) => Ok(i),
            Raw::Float(f) => Ok(f as i64),
            Raw::Null(()) => Ok(0),
            Raw::Str(text) => {
                let text = text.trim();
                if let Ok(i) = text.parse::<i64>() {
                    return Ok(i);
                }
                s3lite_time::parse_duration_nanos(text)
                    .map(|n| n as i64)
                    .map_err(|error| serde::de::Error::custom(error.to_string()))
            }
        }
    }
}

// BatchJobRetry stores retry configuration used in the event of failures.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BatchJobRetry {
    #[serde(skip)]
    pub line: i64,
    #[serde(skip)]
    pub col: i64,
    #[serde(rename = "attempts", default)]
    pub attempts: i64, // number of retry attempts
    #[serde(rename = "delay", default, with = "go_duration_ns")]
    pub delay: i64, // delay between each retries (time.Duration, nanoseconds)
}

impl BatchJobRetry {
    // Validate validates input replicate retries.
    pub fn ensure_valid(&self) -> Result<()> {
        if self.attempts < 0 {
            return Err(BatchJobYamlErr {
                line: self.line,
                col: self.col,
                msg: "Invalid arguments specified".to_string(),
            }
            .into());
        }

        if self.delay < 0 {
            return Err(BatchJobYamlErr {
                line: self.line,
                col: self.col,
                msg: "Invalid arguments specified".to_string(),
            }
            .into());
        }

        Ok(())
    }
}

//   # snowball based archive transfer is by default enabled when source
//   # is local and target is remote which is also s3.lite.
//   snowball:
//     disable: false # optionally turn-off snowball archive transfer
//     batch: 100 # upto this many objects per archive
//     inmemory: true # indicates if the archive must be staged locally or in-memory
//     compress: true # S2/Snappy compressed archive
//     smallerThan: 5MiB # create archive for all objects smaller than 5MiB
//     skipErrs: false # skips any source side read() errors

// BatchJobSnowball describes the snowball feature when replicating objects from a local source to a remote target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BatchJobSnowball {
    #[serde(skip)]
    pub line: i64,
    #[serde(skip)]
    pub col: i64,
    #[serde(rename = "disable", default)]
    pub disable: Option<bool>,
    #[serde(rename = "batch", default)]
    pub batch: Option<i64>,
    #[serde(rename = "inmemory", default)]
    pub in_memory: Option<bool>,
    #[serde(rename = "compress", default)]
    pub compress: Option<bool>,
    #[serde(rename = "smallerThan", default)]
    pub smaller_than: Option<String>,
    #[serde(rename = "skipErrs", default)]
    pub skip_errs: Option<bool>,
}

impl BatchJobSnowball {
    // Validate the snowball parameters in the job description
    pub fn ensure_valid(&self) -> Result<()> {
        if *self.batch.as_ref().unwrap() <= 0 {
            return Err(BatchJobYamlErr {
                line: self.line,
                col: self.col,
                msg: "batch number should be non positive zero".to_string(),
            }
            .into());
        }
        if let Err(error) = units::parse_bytes(self.smaller_than.as_ref().unwrap()) {
            return Err(BatchJobYamlErr {
                line: self.line,
                col: self.col,
                msg: error.to_string(),
            }
            .into());
        }
        Ok(())
    }
}

// BatchJobSizeFilter supports size based filters - LesserThan and GreaterThan
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BatchJobSizeFilter {
    #[serde(skip)]
    pub line: i64,
    #[serde(skip)]
    pub col: i64,
    #[serde(rename = "lessThan", default)]
    pub(crate) upper_bound: BatchJobSize,
    #[serde(rename = "greaterThan", default)]
    pub(crate) lower_bound: BatchJobSize,
}

impl BatchJobSizeFilter {
    // InRange returns true in the following cases and false otherwise,
    // - sf.LowerBound < sz, when sf.LowerBound alone is specified
    // - sz < sf.UpperBound, when sf.UpperBound alone is specified
    // - sf.LowerBound < sz < sf.UpperBound when both are specified,
    pub fn in_range(&self, size: i64) -> bool {
        if self.upper_bound.0 > 0 && size > self.upper_bound.0 {
            return false;
        }

        if self.lower_bound.0 > 0 && size < self.lower_bound.0 {
            return false;
        }
        true
    }

    // Validate checks if sf is a valid batch-job size filter
    pub fn ensure_valid(&self) -> Result<()> {
        if self.lower_bound.0 > 0 && self.upper_bound.0 > 0 && self.lower_bound.0 >= self.upper_bound.0 {
            return Err(BatchJobYamlErr {
                line: self.line,
                col: self.col,
                msg: "invalid batch-job size filter".to_string(),
            }
            .into());
        }
        Ok(())
    }
}

// BatchJobSize supports humanized byte values in yaml files type BatchJobSize uint64
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct BatchJobSize(pub i64);

// serde glue for BatchJobSize (stands in for yaml.Unmarshaler / json int64)
impl<'de> Deserialize<'de> for BatchJobSize {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Text(String),
            Integer(i64),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Text(text) => units::parse_bytes(&text)
                .map(|value| BatchJobSize(value as i64))
                .map_err(serde::de::Error::custom),
            Raw::Integer(integer) => Ok(BatchJobSize(integer)),
        }
    }
}

impl Serialize for BatchJobSize {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_i64(self.0)
    }
}
