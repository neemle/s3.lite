//! Principal (principal.go).
use crate::domain::policy::principal;
use crate::domain::policy::gojson::marshal_string;
use base64::Engine as _;
use std::fmt::Write as _;
use crate::domain::kernel::{set, wildcard};

/// Principal - policy principal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Principal {
    pub aws: set::StringSet,
}

/// IntoPrincipalList - variadic helper for `NewPrincipal`.
pub trait IntoPrincipalList {
    fn into_principal_list(self) -> Vec<String>;
}
impl IntoPrincipalList for &str {
    fn into_principal_list(self) -> Vec<String> {
        vec![self.to_string()]
    }
}
impl IntoPrincipalList for String {
    fn into_principal_list(self) -> Vec<String> {
        vec![self]
    }
}
impl IntoPrincipalList for Vec<String> {
    fn into_principal_list(self) -> Vec<String> {
        self
    }
}
impl IntoPrincipalList for Vec<&str> {
    fn into_principal_list(self) -> Vec<String> {
        self.into_iter().map(std::string::ToString::to_string).collect()
    }
}
impl<const N: usize> IntoPrincipalList for [&str; N] {
    fn into_principal_list(self) -> Vec<String> {
        self.iter().map(std::string::ToString::to_string).collect()
    }
}

/// NewPrincipal - creates new Principal.
pub fn new_principal<T: IntoPrincipalList>(principals: T) -> Principal {
    Principal { aws: set::create_string_set(principals.into_principal_list()) }
}

impl Principal {
    /// IsValid - checks whether Principal is valid or not.
    pub fn is_valid(&self) -> bool {
        !self.aws.is_empty()
    }

    /// Equals - returns true if principals are equal.
    pub fn equals(&self, principal: &Principal) -> bool {
        self.aws.equals(&principal.aws)
    }

    /// Intersection - returns principals available in both Principal.
    pub fn intersection(&self, principal: &Principal) -> set::StringSet {
        self.aws.intersection(&principal.aws)
    }

    /// Match - matches given principal is wildcard matching with Principal.
    pub fn match_(&self, principal: &str) -> bool {
        self.aws.to_slice().iter().any(|pattern| wildcard::match_simple(pattern, principal))
    }

    /// String - fmt.Sprintf("%v", principal): the struct with its set printed as a slice.
    pub fn string(&self) -> String {
        format!("{{[{}]}}", self.aws.0.iter().cloned().collect::<Vec<_>>().join(" "))
    }

    pub(super) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        if !self.is_valid() {
            return Err(format!("invalid principal {}", self.string()));
        }
        out.push_str("{\"AWS\":[");
        for (i, principal) in self.aws.0.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            marshal_string(principal, out);
        }
        out.push_str("]}");
        Ok(())
    }
}
