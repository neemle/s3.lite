//! Configuration storage, migration and environment handling through the public API.
mod config_environment_tests;
mod config_help_tests;
mod config_migration_tests;
mod config_reload_fixture;
mod config_reload_tests;
mod config_persistence_tests;
mod config_storage_conditions_tests;
mod config_storage_fixture_tests;
mod config_validation_remote_tests;
mod config_validation_tests;
mod stored_config_tests;

/// The help registry is one per process.
static HELP_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
