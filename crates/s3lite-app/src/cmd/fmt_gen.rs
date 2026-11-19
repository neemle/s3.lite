//! PORT OF go-src/cmd/fmt-gen.go (119 lines)
#![warn(unused_must_use)]
use super::*;
use s3lite_kernel::domain::kernel::gojson;
use std::path::PathBuf;

// fatal prints the message to stderr and exits with status 1 (Go log.Fatal).
fn fatal(message: impl std::fmt::Display) -> ! {
    eprintln!("{message}");
    std::process::exit(1)
}

/// Writes the `format.json` of every drive of every pool into one zip archive.
struct FormatExporter {
    app: App,
    deployment_id: String,
    archive: ZipOut,
}

impl FormatExporter {
    fn export_pool(&mut self, pool: &PoolEndpoints) {
        let mut format = new_format_erasure_v3(pool.set_count, pool.drives_per_set);
        format.format_meta_v1.id = self.deployment_id.clone();
        for set_index in 0..pool.set_count { // for each erasure set
            for drive_index in 0..pool.drives_per_set {
                self.export_drive(pool, &format, set_index, drive_index);
            }
        }
    }

    fn export_drive(&mut self, pool: &PoolEndpoints, format: &FormatErasureV3, set_index: usize, drive_index: usize) {
        let mut drive_format = format.duplicate();
        drive_format.erasure.this = format.erasure.sets[set_index][drive_index].clone();
        if !self.deployment_id.is_empty() {
            drive_format.format_meta_v1.id = self.deployment_id.clone();
        }
        let drive = &pool.endpoints[set_index * pool.drives_per_set + drive_index];
        let format_bytes = match gojson::to_vec(&drive_format).map_err(anyhow::Error::from) {
            Ok(bytes) => bytes,
            Err(err) => fatal(format!("failed to marshal format.json for {}: {}", drive.string(), err)),
        };
        let format_path = PathBuf::from(&drive.host).join(&drive.path).join(self.app.rt.sys_dirs().meta()).join("format.json");
        let _ = embed_file_in_zip(&mut self.archive, &format_path.to_string_lossy(), &format_bytes, FileMode(0o600)); // Go ignores the returned error
    }
}

pub(crate) fn fmt_gen_main(app: App, ctxt: &StartArgs, deployment_id: &str) {
    init_sys_dirs(app);
    // TODO(port): globalServerCtxt is a mutable global (Go passes &globalServerCtxt)
    let err = build_server_ctxt(ctxt, &mut app.rt.server_ctxt.write());
    if let Err(err) = err {
        fatal(err);
    }
    handle_common_args(app, app.rt.server_ctxt.read().clone());
    let (pools, _) = match s3lite_services::envs::types_env::with_endpoint_ctx(app, |server| create_server_endpoints(&app.rt.srv_addr.read(), &app.rt.server_ctxt.read().layout.pools, app.rt.server_ctxt.read().layout.legacy, server)) {
        Ok(value) => value,
        Err(err) => fatal(err),
    };
    let zip_file = match std::fs::File::create("format.json.zip") {
        Ok(file) => file,
        Err(err) => fatal(format!("failed to create format.json.zip: {err}")),
    };
    let mut exporter = FormatExporter { app, deployment_id: deployment_id.to_string(), archive: ZipOut::new(Box::new(zip_file)) };
    for pool in pools.iter() { // for each pool
        exporter.export_pool(pool);
    }
    let _ = exporter.archive.close(); // Go ignores the returned error
}
