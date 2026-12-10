use super::*;

#[test]
fn storage_class_lookup_propagates_invalid_parities_and_accepts_zero_rrs() {
    for key in ["standard", "rrs"] {
        let error = storageclass::lookup_config(&values(&[(key, "EC:five")]), 8).unwrap_err();
        assert!(error.to_string().contains("invalid digit"), "{key}: {error}");
    }
    let error = storageclass::lookup_config(&values(&[("standard", "EC:5")]), 8).unwrap_err();
    assert!(error.to_string().contains("Standard storage class parity 5"));
    let standard = storageclass::lookup_config(&values(&[("rrs", "EC:0")]), 8).unwrap();
    assert_eq!(standard.get_parity_for_sc(storageclass::RRS), 0);

    let mut reduced_only = storageclass::Config::default();
    reduced_only.rrs.parity = 1;
    let mut config = Config::default();
    storageclass::set_storage_class(&mut config, &reduced_only);
    assert_eq!(config.kv(STORAGE_CLASS_SUB_SYS, DEFAULT).get_value("rrs"), "EC:1");
}
