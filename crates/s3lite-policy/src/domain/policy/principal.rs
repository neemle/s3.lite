//! Principal (principal.go).
use super::*;
use crate::domain::kernel::{set, wildcard};

/// Principal - policy principal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Principal {
    pub AWS: set::StringSet,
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
pub fn NewPrincipal<T: IntoPrincipalList>(principals: T) -> Principal {
    Principal { AWS: set::CreateStringSet(principals.into_principal_list()) }
}

impl Principal {
    /// IsValid - checks whether Principal is valid or not.
    pub fn IsValid(&self) -> bool {
        !self.AWS.is_empty()
    }

    /// Equals - returns true if principals are equal.
    pub fn Equals(&self, principal: &Principal) -> bool {
        self.AWS.Equals(&principal.AWS)
    }

    /// Intersection - returns principals available in both Principal.
    pub fn Intersection(&self, principal: &Principal) -> set::StringSet {
        self.AWS.Intersection(&principal.AWS)
    }

    /// Match - matches given principal is wildcard matching with Principal.
    pub fn Match(&self, principal: &str) -> bool {
        self.AWS.ToSlice().iter().any(|pattern| wildcard::MatchSimple(pattern, principal))
    }

    /// Clone clones Principal structure
    pub fn Clone(&self) -> Principal {
        self.clone()
    }

    /// String - fmt.Sprintf("%v", principal): the struct with its set printed as a slice.
    pub fn String(&self) -> String {
        format!("{{[{}]}}", self.AWS.0.iter().cloned().collect::<Vec<_>>().join(" "))
    }

    pub(super) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        if !self.IsValid() {
            return Err(format!("invalid principal {}", self.String()));
        }
        out.push_str("{\"AWS\":[");
        for (i, p) in self.AWS.0.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            marshal_string(p, out);
        }
        out.push_str("]}");
        Ok(())
    }
}
