//! PORT OF go-src/internal/event/errors.go (153 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// IsEventError - checks whether given error is event error or not.
pub fn IsEventError(err: &Error) -> bool {
    if err.downcast_ref::<ErrInvalidFilterName>().is_some() {
        return true;
    }
    if err.downcast_ref::<ErrFilterNamePrefix>().is_some() {
        return true;
    }
    if err.downcast_ref::<ErrFilterNameSuffix>().is_some() {
        return true;
    }
    if err.downcast_ref::<ErrInvalidFilterValue>().is_some() {
        return true;
    }
    if err.downcast_ref::<ErrDuplicateEventName>().is_some() {
        return true;
    }
    if err.downcast_ref::<ErrUnsupportedConfiguration>().is_some() {
        return true;
    }
    if err.downcast_ref::<ErrDuplicateQueueConfiguration>().is_some() {
        return true;
    }
    if err.downcast_ref::<ErrUnknownRegion>().is_some() {
        return true;
    }
    if err.downcast_ref::<ErrARNNotFound>().is_some() {
        return true;
    }
    if err.downcast_ref::<ErrInvalidARN>().is_some() {
        return true;
    }
    if err.downcast_ref::<ErrInvalidEventName>().is_some() {
        return true;
    }

    false
}

// ErrInvalidFilterName - invalid filter name error.
#[derive(Debug, Clone, Default)]
pub struct ErrInvalidFilterName {
    pub FilterName: String,
}

impl ErrInvalidFilterName {
    pub fn Error(&self) -> String {
        format!("invalid filter name '{}'", self.FilterName)
    }
}
impl std::fmt::Display for ErrInvalidFilterName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrInvalidFilterName {}

// ErrFilterNamePrefix - more than one prefix usage error.
#[derive(Debug, Clone, Default)]
pub struct ErrFilterNamePrefix {}

impl ErrFilterNamePrefix {
    pub fn Error(&self) -> String {
        "more than one prefix in filter rule".to_string()
    }
}
impl std::fmt::Display for ErrFilterNamePrefix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrFilterNamePrefix {}

// ErrFilterNameSuffix - more than one suffix usage error.
#[derive(Debug, Clone, Default)]
pub struct ErrFilterNameSuffix {}

impl ErrFilterNameSuffix {
    pub fn Error(&self) -> String {
        "more than one suffix in filter rule".to_string()
    }
}
impl std::fmt::Display for ErrFilterNameSuffix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrFilterNameSuffix {}

// ErrInvalidFilterValue - invalid filter value error.
#[derive(Debug, Clone, Default)]
pub struct ErrInvalidFilterValue {
    pub FilterValue: String,
}

impl ErrInvalidFilterValue {
    pub fn Error(&self) -> String {
        format!("invalid filter value '{}'", self.FilterValue)
    }
}
impl std::fmt::Display for ErrInvalidFilterValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrInvalidFilterValue {}

// ErrDuplicateEventName - duplicate event name error.
#[derive(Debug, Clone)]
pub struct ErrDuplicateEventName {
    pub EventName: Name,
}

impl ErrDuplicateEventName {
    pub fn Error(&self) -> String {
        format!("duplicate event name '{}' found", self.EventName)
    }
}
impl std::fmt::Display for ErrDuplicateEventName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrDuplicateEventName {}

// ErrUnsupportedConfiguration - unsupported configuration error.
#[derive(Debug, Clone, Default)]
pub struct ErrUnsupportedConfiguration {}

impl ErrUnsupportedConfiguration {
    pub fn Error(&self) -> String {
        "topic or cloud function configuration is not supported".to_string()
    }
}
impl std::fmt::Display for ErrUnsupportedConfiguration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrUnsupportedConfiguration {}

// ErrDuplicateQueueConfiguration - duplicate queue configuration error.
#[derive(Debug, Clone)]
pub struct ErrDuplicateQueueConfiguration {
    pub Queue: Queue,
}

impl ErrDuplicateQueueConfiguration {
    pub fn Error(&self) -> String {
        let message: String;
        match quick_xml::se::to_string_with_root("QueueConfiguration", &self.Queue) {
            Err(_xerr) => {
                message = format!("{:?}", self.Queue);
            }
            Ok(data) => {
                message = data;
            }
        }

        format!("duplicate queue configuration {}", message)
    }
}
impl std::fmt::Display for ErrDuplicateQueueConfiguration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrDuplicateQueueConfiguration {}

// ErrUnknownRegion - unknown region error.
#[derive(Debug, Clone, Default)]
pub struct ErrUnknownRegion {
    pub Region: String,
}

impl ErrUnknownRegion {
    pub fn Error(&self) -> String {
        format!("unknown region '{}'", self.Region)
    }
}
impl std::fmt::Display for ErrUnknownRegion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrUnknownRegion {}

// ErrARNNotFound - ARN not found error.
#[derive(Debug, Clone)]
pub struct ErrARNNotFound {
    pub ARN: ARN,
}

impl ErrARNNotFound {
    pub fn Error(&self) -> String {
        format!("ARN '{}' not found", self.ARN)
    }
}
impl std::fmt::Display for ErrARNNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrARNNotFound {}

// ErrInvalidARN - invalid ARN error.
#[derive(Debug, Clone, Default)]
pub struct ErrInvalidARN {
    pub ARN: String,
}

impl ErrInvalidARN {
    pub fn Error(&self) -> String {
        format!("invalid ARN '{}'", self.ARN)
    }
}
impl std::fmt::Display for ErrInvalidARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrInvalidARN {}

// ErrInvalidEventName - invalid event name error.
#[derive(Debug, Clone, Default)]
pub struct ErrInvalidEventName {
    pub Name: String,
}

impl ErrInvalidEventName {
    pub fn Error(&self) -> String {
        format!("invalid event name '{}'", self.Name)
    }
}
impl std::fmt::Display for ErrInvalidEventName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrInvalidEventName {}
