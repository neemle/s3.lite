use super::{print_config_error, report_config_error};

#[test]
fn without_a_hook_the_warning_includes_the_setting_and_underlying_error() {
    let error = anyhow::anyhow!("inline block value bigger than recommended max of 128KiB");
    report_config_error(None, error, "512KiB", &mut |message| {
        assert_eq!(
            message.to_string(),
            "config: 512KiB: inline block value bigger than recommended max of 128KiB"
        );
        print_config_error(message);
    });
}
