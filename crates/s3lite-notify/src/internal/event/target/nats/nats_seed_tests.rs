use super::NATSArgs;
use crate::internal::event::target::test_queue_directory::QueueDirectory;

#[test]
fn nats_reports_an_unreadable_seed_file_before_connecting() {
    let directory = QueueDirectory::new();
    let file = directory.path().join("user.nk");
    let settings = NATSArgs { n_key_seed: file.to_string_lossy().into_owned(), ..Default::default() };

    let error = settings.connect_options().unwrap_err();

    assert!(error.to_string().contains("unable to read NATS NKey seed file"));
}

#[test]
fn nats_passes_the_seed_from_a_file_or_inline_configuration_to_its_client() {
    let seed = nkeys::KeyPair::new_user().seed().unwrap();
    let directory = QueueDirectory::new();
    let file = directory.path().join("user.nk");
    std::fs::write(&file, format!("{seed}\n")).unwrap();
    let mut settings = NATSArgs {
        n_key_seed: file.to_string_lossy().into_owned(),
        token: "fixture-auth-token".into(),
        ..Default::default()
    };

    assert!(settings.nkey_seed().unwrap() == seed);
    settings.connect_options().unwrap();

    settings.n_key_seed = seed.clone();
    assert!(settings.nkey_seed().unwrap() == seed);
    settings.connect_options().unwrap();

    std::fs::write(&file, "this is not a seed").unwrap();
    settings.n_key_seed = file.to_string_lossy().into_owned();
    let error = settings.connect_options().unwrap_err();
    assert_eq!(error.to_string(), "invalid NATS NKey seed file");
}
