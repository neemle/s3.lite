use crate::cmd::{
    HostPorts, config_log_if,
    config_log_once_console_fn, config_log_once_fn, get_srv_mode, get_user_agent, global_root_cert_store, new_http_transport_with_client_certs,
};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use anyhow::anyhow;
use crate::internal::{config, logger};
use crate::lowered::cmd_config_current_config_applier::apply_args::ApplyArgs;

pub async fn apply_logger_webhook(host: HostPorts<'_>, apply_args: &ApplyArgs<'_>) {
    let mut logger_cfg = match logger::lookup_config_for_sub_sys(apply_args.ctx, apply_args.server_config, config::LOGGER_WEBHOOK_SUB_SYS) {
        Ok(logger_config) => logger_config,
        Err(error) => {
            config_log_if(apply_args.ctx, Some(&anyhow!("Unable to load logger webhook config: {error}")), &[]);
            Default::default()
        }
    };
    let user_agent = get_user_agent(get_srv_mode(host));
    for (_n, target) in logger_cfg.http.iter_mut() {
        if target.enabled {
            target.log_once_if = Some(config_log_once_console_fn());
            target.user_agent = user_agent.clone();
            target.transport = Some(new_http_transport_with_client_certs(host, &target.client_cert, &target.client_key).await);
        }
    }
    // Webhook workers outlive the bounded configuration reload.
    let errs = logger::update_http_webhooks(&GLOBAL_CONTEXT, &logger_cfg.http).await;
    if !errs.is_empty() {
        config_log_if(apply_args.ctx, Some(&anyhow!("Unable to update logger webhook config: {errs:?}")), &[]);
    }
}

pub async fn apply_audit_webhook(host: HostPorts<'_>, apply_args: &ApplyArgs<'_>) {
    let mut logger_cfg = match logger::lookup_config_for_sub_sys(apply_args.ctx, apply_args.server_config, config::AUDIT_WEBHOOK_SUB_SYS) {
        Ok(logger_config) => logger_config,
        Err(error) => {
            config_log_if(apply_args.ctx, Some(&anyhow!("Unable to load audit webhook config: {error}")), &[]);
            Default::default()
        }
    };
    let user_agent = get_user_agent(get_srv_mode(host));
    for (_n, target) in logger_cfg.audit_webhook.iter_mut() {
        if target.enabled {
            target.log_once_if = Some(config_log_once_console_fn());
            target.user_agent = user_agent.clone();
            target.transport = Some(new_http_transport_with_client_certs(host, &target.client_cert, &target.client_key).await);
        }
    }

    // Both the queue worker and disk replay follow the server lifetime.
    let errs = logger::update_audit_webhooks(&GLOBAL_CONTEXT, &logger_cfg.audit_webhook).await;
    if !errs.is_empty() {
        config_log_if(apply_args.ctx, Some(&anyhow!("Unable to update audit webhook targets: {errs:?}")), &[]);
    }
}

pub async fn apply_audit_kafka(host: HostPorts<'_>, apply_args: &ApplyArgs<'_>) {
    let mut logger_cfg = match logger::lookup_config_for_sub_sys(apply_args.ctx, apply_args.server_config, config::AUDIT_KAFKA_SUB_SYS) {
        Ok(logger_config) => logger_config,
        Err(error) => {
            config_log_if(apply_args.ctx, Some(&anyhow!("Unable to load audit kafka config: {error}")), &[]);
            Default::default()
        }
    };
    for (_n, target) in logger_cfg.audit_kafka.iter_mut() {
        if target.enabled {
            if target.tls.enable {
                target.tls.root_c_as = global_root_cert_store(host).map(|apply_args| (*apply_args).clone());
            }
            target.log_once = Some(config_log_once_fn());
        }
    }
    // The Kafka disk replay follows the server lifetime as well.
    let errs = logger::update_audit_kafka_targets(&GLOBAL_CONTEXT, &logger_cfg).await;
    if !errs.is_empty() {
        config_log_if(apply_args.ctx, Some(&anyhow!("Unable to update audit kafka targets: {errs:?}")), &[]);
    }
}
