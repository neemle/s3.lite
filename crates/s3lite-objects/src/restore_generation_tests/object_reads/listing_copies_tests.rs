use super::*;

#[tokio::test]
async fn a_listing_read_refuses_copies_that_disagree_about_the_part_they_hold() {
    let info = object_info();
    let error = diverging_part_copies(&info)
        .read_listing_file_info("reports", "report.csv")
        .await
        .unwrap_err();
    assert!(
        is_err_read_quorum(&error),
        "four drives agree on the parity, no two agree on the part: {error:#}"
    );
}
