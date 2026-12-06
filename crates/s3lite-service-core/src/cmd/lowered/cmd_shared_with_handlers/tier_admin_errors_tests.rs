use super::*;

#[test]
fn tier_admin_errors_distinguish_absent_tiers_invalid_names_and_duplicate_tiers() {
    for (error, status, code) in [
        (&*ERR_TIER_NOT_FOUND, 404, "XS3liteAdminTierNotFound"),
        (&*ERR_TIER_NAME_NOT_UPPERCASE, 400, "XS3liteAdminTierNameNotUpperCase"),
        (&*ERR_TIER_ALREADY_EXISTS, 409, "XS3liteAdminTierAlreadyExists"),
    ] {
        assert_eq!((error.status_code, error.code.as_str()), (status, code));
        assert!(!error.message.is_empty());
    }
}
