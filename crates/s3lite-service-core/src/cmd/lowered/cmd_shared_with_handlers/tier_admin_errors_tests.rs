use super::*;

#[test]
fn tier_admin_errors_distinguish_absent_tiers_invalid_names_and_duplicate_tiers() {
    for (error, status, code) in [
        (&*ERR_TIER_NOT_FOUND, 404, "XMinioAdminTierNotFound"),
        (&*ERR_TIER_NAME_NOT_UPPERCASE, 400, "XMinioAdminTierNameNotUpperCase"),
        (&*ERR_TIER_ALREADY_EXISTS, 409, "XMinioAdminTierAlreadyExists"),
    ] {
        assert_eq!((error.status_code, error.code.as_str()), (status, code));
        assert!(!error.message.is_empty());
    }
}
