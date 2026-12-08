
/// Helper methods of the reference's MapClaims.
pub trait MapClaimsExt {
    fn verify_expires_at(&self, cmp: i64, request: bool) -> bool;
    fn verify_issued_at(&self, cmp: i64, request: bool) -> bool;
    fn verify_not_before(&self, cmp: i64, request: bool) -> bool;
}
