//! The system directory name is explicit state: the runtime state records it once at boot (default `.s3lite.sys`), the
//! object layer dependencies carry it, and the volume names derived from it follow.
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_services::cmd::*;

#[test]
fn the_runtime_state_records_the_system_directory_once() {
    let runtime = RuntimeState::new();
    assert_eq!(runtime.sys_dirs().meta(), ".s3lite.sys", "the standard name until the boot code has set it");
    runtime.set_sys_dirs(SysDirs::new(".other.sys").unwrap()).unwrap();
    assert_eq!(runtime.sys_dirs().meta(), ".other.sys");
    assert!(runtime.set_sys_dirs(SysDirs::new(".other.sys").unwrap()).is_ok(), "the same value again is accepted");
    assert!(runtime.set_sys_dirs(SysDirs::standard()).is_err(), "a different value is refused, never swapped");
    assert_eq!(runtime.sys_dirs().meta(), ".other.sys");
}

#[test]
fn the_object_layer_dependencies_carry_the_name_and_its_derived_volumes() {
    let test_standalone = ObjectLayerDeps::standalone();
    assert_eq!(test_standalone.sys.meta(), ".s3lite.sys");
    assert_eq!(test_standalone.sys.multipart(), ".s3lite.sys/multipart");
    let legacy = ObjectLayerDeps::standalone_with(SysDirs::new(".other.sys").unwrap());
    assert_eq!(legacy.sys.tmp(), ".other.sys/tmp");
    assert_eq!(legacy.sys.trash(), ".other.sys/tmp/.trash");
    assert_eq!(legacy.sys.config(), ".other.sys/config");
}
