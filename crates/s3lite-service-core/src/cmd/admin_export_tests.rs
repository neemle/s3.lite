use super::*;
use s3lite_types::reloc::api_errors::ERR_INVALID_REQUEST;

#[test]
fn an_admin_authorization_request_keeps_the_order_of_its_requested_actions() {
    let one = policy::SERVER_INFO_ADMIN_ACTION;
    let more = [one, policy::SITE_REPLICATION_ADD_ACTION];
    assert_eq!(one.into_actions(), [one]);
    assert_eq!(more.into_actions(), more);
}

#[test]
fn iam_archive_failures_identify_the_failed_file_entity_and_operation() {
    let ctx = Ctx::background();
    let response = export_error(&ctx, "disk is offline", "policies.json", "");
    assert!(
        response
            .description
            .contains("error exporting policies.json with: disk is offline")
    );
    let response = export_error(&ctx, "disk is offline", "policies.json", "backup-reader");
    assert!(
        response
            .description
            .contains("error exporting backup-reader from policies.json with: disk is offline")
    );

    let response = import_error(&ctx, "malformed policy", "policies.json", "");
    assert!(
        response
            .description
            .contains("error importing policies.json with: malformed policy")
    );
    let response = import_error(&ctx, "malformed policy", "policies.json", "backup-reader");
    assert!(
        response
            .description
            .contains("error importing backup-reader from policies.json with: malformed policy")
    );
    for (entity, diagnostic) in [
        ("", "error importing policies.json with: malformed policy"),
        (
            "backup-reader",
            "error importing backup-reader from policies.json with: malformed policy",
        ),
    ] {
        let response =
            import_error_with_api_err(&ctx, ERR_INVALID_REQUEST, "malformed policy", "policies.json", entity);
        assert_eq!(response.http_status_code, 400);
        assert!(response.description.contains(diagnostic));
    }
}
