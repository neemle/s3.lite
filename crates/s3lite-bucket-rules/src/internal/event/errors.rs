//! PORT OF go-src/internal/event/errors.go (153 lines)
#![warn(unused_must_use)]
use crate::internal::event::arn::ARN;
use crate::internal::event::config::Queue;
use crate::internal::event::name::Name;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use crate::prelude::Error;

// IsEventError - checks whether given error is event error or not.
pub fn is_event_error(err: &Error) -> bool {
    err.downcast_ref::<ErrInvalidFilterName>().is_some()
        || err.downcast_ref::<ErrFilterNamePrefix>().is_some()
        || err.downcast_ref::<ErrFilterNameSuffix>().is_some()
        || err.downcast_ref::<ErrInvalidFilterValue>().is_some()
        || err.downcast_ref::<ErrDuplicateEventName>().is_some()
        || err.downcast_ref::<ErrUnsupportedConfiguration>().is_some()
        || err.downcast_ref::<ErrDuplicateQueueConfiguration>().is_some()
        || err.downcast_ref::<ErrUnknownRegion>().is_some()
        || err.downcast_ref::<ErrARNNotFound>().is_some()
        || err.downcast_ref::<ErrInvalidARN>().is_some()
        || err.downcast_ref::<ErrInvalidEventName>().is_some()
}

// ErrInvalidFilterName - invalid filter name error.
#[derive(Debug, Clone, Default)]
pub struct ErrInvalidFilterName {
    pub filter_name: String,
}

impl ErrInvalidFilterName {
    pub fn error(&self) -> String {
        format!("invalid filter name '{}'", self.filter_name)
    }
}
impl std::fmt::Display for ErrInvalidFilterName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrInvalidFilterName {}

// ErrFilterNamePrefix - more than one prefix usage error.
#[derive(Debug, Clone, Default)]
pub struct ErrFilterNamePrefix {}

impl ErrFilterNamePrefix {
    pub fn error(&self) -> String {
        "more than one prefix in filter rule".to_string()
    }
}
impl std::fmt::Display for ErrFilterNamePrefix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrFilterNamePrefix {}

// ErrFilterNameSuffix - more than one suffix usage error.
#[derive(Debug, Clone, Default)]
pub struct ErrFilterNameSuffix {}

impl ErrFilterNameSuffix {
    pub fn error(&self) -> String {
        "more than one suffix in filter rule".to_string()
    }
}
impl std::fmt::Display for ErrFilterNameSuffix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrFilterNameSuffix {}

// ErrInvalidFilterValue - invalid filter value error.
#[derive(Debug, Clone, Default)]
pub struct ErrInvalidFilterValue {
    pub filter_value: String,
}

impl ErrInvalidFilterValue {
    pub fn error(&self) -> String {
        format!("invalid filter value '{}'", self.filter_value)
    }
}
impl std::fmt::Display for ErrInvalidFilterValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrInvalidFilterValue {}

// ErrDuplicateEventName - duplicate event name error.
#[derive(Debug, Clone)]
pub struct ErrDuplicateEventName {
    pub event_name: Name,
}

impl ErrDuplicateEventName {
    pub fn error(&self) -> String {
        format!("duplicate event name '{}' found", self.event_name)
    }
}
impl std::fmt::Display for ErrDuplicateEventName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrDuplicateEventName {}

// ErrUnsupportedConfiguration - unsupported configuration error.
#[derive(Debug, Clone, Default)]
pub struct ErrUnsupportedConfiguration {}

impl ErrUnsupportedConfiguration {
    pub fn error(&self) -> String {
        "topic or cloud function configuration is not supported".to_string()
    }
}
impl std::fmt::Display for ErrUnsupportedConfiguration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrUnsupportedConfiguration {}

// ErrDuplicateQueueConfiguration - duplicate queue configuration error.
#[derive(Debug, Clone)]
pub struct ErrDuplicateQueueConfiguration {
    pub queue: Queue,
}

impl ErrDuplicateQueueConfiguration {
    pub fn error(&self) -> String {
        // The queue is plain data (strings and event names), so writing it as XML cannot fail.
        let message = quick_xml::se::to_string_with_root("QueueConfiguration", &self.queue).unwrap_or_default();

        format!("duplicate queue configuration {}", message)
    }
}
impl std::fmt::Display for ErrDuplicateQueueConfiguration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrDuplicateQueueConfiguration {}

// ErrUnknownRegion - unknown region error.
#[derive(Debug, Clone, Default)]
pub struct ErrUnknownRegion {
    pub region: String,
}

impl ErrUnknownRegion {
    pub fn error(&self) -> String {
        format!("unknown region '{}'", self.region)
    }
}
impl std::fmt::Display for ErrUnknownRegion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrUnknownRegion {}

// ErrARNNotFound - ARN not found error.
#[derive(Debug, Clone)]
pub struct ErrARNNotFound {
    pub arn: ARN,
}

impl ErrARNNotFound {
    pub fn error(&self) -> String {
        format!("ARN '{}' not found", self.arn)
    }
}
impl std::fmt::Display for ErrARNNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrARNNotFound {}

// ErrInvalidARN - invalid ARN error.
#[derive(Debug, Clone, Default)]
pub struct ErrInvalidARN {
    pub arn: String,
}

impl ErrInvalidARN {
    pub fn error(&self) -> String {
        format!("invalid ARN '{}'", self.arn)
    }
}
impl std::fmt::Display for ErrInvalidARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrInvalidARN {}

// ErrInvalidEventName - invalid event name error.
#[derive(Debug, Clone, Default)]
pub struct ErrInvalidEventName {
    pub name: String,
}

impl ErrInvalidEventName {
    pub fn error(&self) -> String {
        format!("invalid event name '{}'", self.name)
    }
}
impl std::fmt::Display for ErrInvalidEventName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for ErrInvalidEventName {}
