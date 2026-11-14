//! PORT OF go-src/cmd/batch-job-common-types.go (290 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::pkg::wildcard;
use crate::vendor::humanize;
use crate::vendor::yaml;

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
    // message returns the error message excluding line, col information.
    // Intended to be used in unit tests.
    pub fn message(&self) -> String {
        self.msg.clone()
    }

    // Error implements Error interface
    pub fn Error(&self) -> String {
        format!("{}\n Hint: error near line: {}, col: {}", self.msg, self.line, self.col)
    }
}

impl std::fmt::Display for BatchJobYamlErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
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
    pub Key: String,
    #[serde(rename = "value", default)]
    pub Value: String,
}

// var _ yaml.Unmarshaler = &BatchJobKV{}

impl BatchJobKV {
    // UnmarshalYAML - BatchJobKV extends default unmarshal to extract line, col information.
    // TODO(port): serde_yaml::Value carries no line/column info
    pub fn UnmarshalYAML(&mut self, val: &yaml::Node) -> Result<()> {
        type jobKV = BatchJobKV;
        let tmp: jobKV = val.Decode()?;
        *self = tmp;
        self.line = val.Line;
        self.col = val.Column;
        Ok(())
    }

    // Validate returns an error if key is empty
    pub fn Validate(&self) -> Result<()> {
        if self.Key == "" {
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
    pub fn Empty(&self) -> bool {
        self.Key == "" && self.Value == ""
    }

    // Match matches input kv with kv, value will be wildcard matched depending on the user input
    pub fn Match(&self, ikv: &BatchJobKV) -> bool {
        if self.Empty() {
            return true;
        }
        if self.Key.to_lowercase() == ikv.Key.to_lowercase() {
            return wildcard::Match(&self.Value, &ikv.Value);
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
    pub Endpoint: String,
    #[serde(rename = "token", default)]
    pub Token: String,
}

// var _ yaml.Unmarshaler = &BatchJobNotification{}

impl BatchJobNotification {
    // UnmarshalYAML - BatchJobNotification extends unmarshal to extract line, column information
    pub fn UnmarshalYAML(&mut self, val: &yaml::Node) -> Result<()> {
        type notification = BatchJobNotification;
        let tmp: notification = val.Decode()?;

        *self = tmp;
        self.line = val.Line;
        self.col = val.Column;
        Ok(())
    }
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

    pub fn serialize<S: Serializer>(v: &i64, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_i64(*v)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<i64, D::Error> {
        match Raw::deserialize(d)? {
            Raw::Int(i) => Ok(i),
            Raw::Float(f) => Ok(f as i64),
            Raw::Null(()) => Ok(0),
            Raw::Str(t) => {
                let t = t.trim();
                if let Ok(i) = t.parse::<i64>() {
                    return Ok(i);
                }
                crate::domain::kernel::time::ParseDurationNanos(t)
                    .map(|n| n as i64)
                    .map_err(|e| serde::de::Error::custom(e.to_string()))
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
    pub Attempts: i64, // number of retry attempts
    #[serde(rename = "delay", default, with = "go_duration_ns")]
    pub Delay: i64, // delay between each retries (time.Duration, nanoseconds)
}

// var _ yaml.Unmarshaler = &BatchJobRetry{}

impl BatchJobRetry {
    // UnmarshalYAML - BatchJobRetry extends unmarshal to extract line, column information
    pub fn UnmarshalYAML(&mut self, val: &yaml::Node) -> Result<()> {
        type retry = BatchJobRetry;
        let tmp: retry = val.Decode()?;

        *self = tmp;
        self.line = val.Line;
        self.col = val.Column;
        Ok(())
    }

    // Validate validates input replicate retries.
    pub fn Validate(&self) -> Result<()> {
        if self.Attempts < 0 {
            return Err(BatchJobYamlErr {
                line: self.line,
                col: self.col,
                msg: "Invalid arguments specified".to_string(),
            }
            .into());
        }

        if self.Delay < 0 {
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
    pub Disable: Option<bool>,
    #[serde(rename = "batch", default)]
    pub Batch: Option<i64>,
    #[serde(rename = "inmemory", default)]
    pub InMemory: Option<bool>,
    #[serde(rename = "compress", default)]
    pub Compress: Option<bool>,
    #[serde(rename = "smallerThan", default)]
    pub SmallerThan: Option<String>,
    #[serde(rename = "skipErrs", default)]
    pub SkipErrs: Option<bool>,
}

// var _ yaml.Unmarshaler = &BatchJobSnowball{}

impl BatchJobSnowball {
    // UnmarshalYAML - BatchJobSnowball extends unmarshal to extract line, column information
    pub fn UnmarshalYAML(&mut self, val: &yaml::Node) -> Result<()> {
        type snowball = BatchJobSnowball;
        let tmp: snowball = val.Decode()?;

        *self = tmp;
        self.line = val.Line;
        self.col = val.Column;
        Ok(())
    }

    // Validate the snowball parameters in the job description
    pub fn Validate(&self) -> Result<()> {
        if *self.Batch.as_ref().unwrap() <= 0 {
            return Err(BatchJobYamlErr {
                line: self.line,
                col: self.col,
                msg: "batch number should be non positive zero".to_string(),
            }
            .into());
        }
        if let Err(err) = humanize::ParseBytes(self.SmallerThan.as_ref().unwrap()) {
            return Err(BatchJobYamlErr {
                line: self.line,
                col: self.col,
                msg: err.to_string(),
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
    pub UpperBound: BatchJobSize,
    #[serde(rename = "greaterThan", default)]
    pub LowerBound: BatchJobSize,
}

impl BatchJobSizeFilter {
    // UnmarshalYAML - BatchJobSizeFilter extends unmarshal to extract line, column information
    pub fn UnmarshalYAML(&mut self, val: &yaml::Node) -> Result<()> {
        type sizeFilter = BatchJobSizeFilter;
        let tmp: sizeFilter = val.Decode()?;

        *self = tmp;
        self.line = val.Line;
        self.col = val.Column;
        Ok(())
    }

    // InRange returns true in the following cases and false otherwise,
    // - sf.LowerBound < sz, when sf.LowerBound alone is specified
    // - sz < sf.UpperBound, when sf.UpperBound alone is specified
    // - sf.LowerBound < sz < sf.UpperBound when both are specified,
    pub fn InRange(&self, sz: i64) -> bool {
        if self.UpperBound.0 > 0 && sz > self.UpperBound.0 {
            return false;
        }

        if self.LowerBound.0 > 0 && sz < self.LowerBound.0 {
            return false;
        }
        true
    }

    // Validate checks if sf is a valid batch-job size filter
    pub fn Validate(&self) -> Result<()> {
        if self.LowerBound.0 > 0 && self.UpperBound.0 > 0 && self.LowerBound.0 >= self.UpperBound.0 {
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
pub struct BatchJobSize(pub i64);

impl BatchJobSize {
    // UnmarshalYAML to parse humanized byte values
    pub fn UnmarshalYAML(&mut self, unmarshal: &dyn Fn() -> Result<String>) -> Result<()> {
        let batchExpireSz: String = unmarshal()?;
        let sz = humanize::ParseBytes(&batchExpireSz)?;
        *self = BatchJobSize(sz as i64);
        Ok(())
    }
}

// serde glue for BatchJobSize (stands in for yaml.Unmarshaler / json int64)
impl<'de> Deserialize<'de> for BatchJobSize {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            S(String),
            I(i64),
        }
        match Raw::deserialize(d)? {
            Raw::S(s) => humanize::ParseBytes(&s)
                .map(|v| BatchJobSize(v as i64))
                .map_err(serde::de::Error::custom),
            Raw::I(i) => Ok(BatchJobSize(i)),
        }
    }
}

impl Serialize for BatchJobSize {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_i64(self.0)
    }
}
