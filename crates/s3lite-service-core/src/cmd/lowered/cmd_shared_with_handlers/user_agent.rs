use crate::cmd::{
    SRV_UA_NAME, host_stats,
};
use s3lite_kernel::pkg::env;
use crate::cmd::lowered::cmd_shared_with_handlers::context_bootstrap::is_docker;
use crate::cmd::lowered::cmd_shared_with_handlers::marker_present::{get_helm_version, is_bosh, is_dcos, is_kubernetes, is_pcf_tile, is_source_build};

/// The user agent text, appended piece by piece.
#[derive(Default)]
pub struct UserAgent {
    pub text: String,
}

impl UserAgent {
    pub fn push(&mut self, separator: &str, value: &str) {
        self.text.push_str(separator);
        self.text.push_str(value);
    }

    /// Appends the value of the environment variable, when it is set.
    pub fn push_env(&mut self, separator: &str, variable: &str) {
        let value = env::get_value(variable, "");
        if !value.is_empty() {
            self.push(separator, &value);
        }
    }

    /// The platform and the kind of deployment s3.lite runs in.
    pub fn push_platform(&mut self, mode: &str) {
        self.push(SRV_UA_NAME, " (");
        self.push("", std::env::consts::OS);
        self.push("; ", std::env::consts::ARCH);
        if !mode.is_empty() {
            self.push("; ", mode);
        }
        let deployments = [(is_dcos(), "dcos"), (is_kubernetes(), "kubernetes"), (is_docker(), "docker"), (is_bosh(), "bosh"), (is_source_build(), "source")];
        for (active, name) in deployments {
            if active {
                self.push("; ", name);
            }
        }
    }

    /// The versions of the orchestration that deployed s3.lite (`helm_info_file` holds the labels of the pod).
    pub fn push_orchestration_versions(&mut self, helm_info_file: &str) {
        if is_dcos() {
            // On DC/OS environment try to the get universe package version.
            self.push_env(" universe-", "MARATHON_APP_LABEL_DCOS_PACKAGE_VERSION");
        }
        if is_kubernetes() {
            // In Kubernetes environment, try to fetch the helm package version
            let helm_chart_version = get_helm_version(helm_info_file);
            if !helm_chart_version.is_empty() {
                self.push(" helm-", &helm_chart_version);
            }
            // In Kubernetes environment, try to fetch the Operator, VSPHERE plugin version
            self.push_env(" operator-", "S3LITE_OPERATOR_VERSION");
            self.push_env(" vsphere-plugin-", "S3LITE_VSPHERE_PLUGIN_VERSION");
        }
        if is_pcf_tile() {
            self.push_env(" pcf-tile-", "S3LITE_PCF_TILE_VERSION");
        }
    }

    pub fn push_cpu(&mut self, cpu: Option<host_stats::CpuModel>) {
        if let Some(cpu) = cpu {
            self.push(
                " CPU ",
                &format!(
                    "(total_cpus:{}, total_cores:{}; vendor:{}; family:{}; model:{}; stepping:{}; model_name:{})",
                    cpu.total_cpus, cpu.total_cores, cpu.vendor, cpu.family, cpu.model, cpu.stepping, cpu.model_name
                ),
            );
        }
    }
}
