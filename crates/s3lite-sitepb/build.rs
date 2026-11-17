//! Generates the tonic client and server of `proto/site.proto`. `protoc` comes from the dev image (PROTOC).
fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto/site.proto");
    let mut config = tonic_prost_build::Config::new();
    // bytes fields are `bytes::Bytes`: a document or a chunk is handed on without a copy.
    config.bytes(["."]);
    tonic_prost_build::configure().compile_with_config(config, &["proto/site.proto"], &["proto"])?;
    Ok(())
}
