use crate::{AddServiceAccountReq, UpdateServiceAccountReq};

#[test]
fn service_account_descriptions_are_limited_in_bytes() {
    let fits = "é".repeat(128);
    let too_long = "é".repeat(129);
    let add = |description: &str| AddServiceAccountReq { description: description.into(), ..Default::default() };
    let update = |description: &str| UpdateServiceAccountReq { new_description: description.into(), ..Default::default() };

    add(&fits).ensure_valid().unwrap();
    update(&fits).ensure_valid().unwrap();
    assert!(add(&too_long).ensure_valid().is_err());
    assert!(update(&too_long).ensure_valid().is_err());
}
