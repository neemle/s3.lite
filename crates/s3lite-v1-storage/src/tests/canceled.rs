use super::{filled, s, told};
use s3lite_ports::ports::storage::{FileSlice, FileSource, RenameMove, StorageAPI};
use s3lite_types::cmd::DeleteOptions;
use super::at;

/// What each ported call says on a canceled context: one line per call.
async fn answers(storage: &dyn StorageAPI, ctx: &s3lite_ctx::Ctx) -> Vec<String> {
    let mut said = Vec::new();
    said.push(told(&storage.make_vol(ctx, s("bucket")).await));
    said.push(told(&storage.make_vol_bulk(ctx, vec![s("bucket")]).await));
    said.push(told(&storage.list_vols(ctx).await));
    said.push(told(&storage.stat_vol(ctx, s("bucket")).await));
    said.push(told(&storage.delete_vol(ctx, s("bucket"), false).await));
    said.push(told(&storage.read_all(ctx, s("bucket"), s("top")).await));
    said.push(told(&storage.write_all(ctx, s("bucket"), s("top"), Vec::new()).await));
    said.push(told(&storage.delete_bulk(ctx, s("bucket"), vec![s("top")]).await));
    said.push(told(&storage.list_dir(ctx, s(""), at("bucket", "dir"), -1).await));
    said.push(told(&storage.append_file(ctx, s("bucket"), s("top"), Vec::new()).await));
    said.push(told(&storage.rename_file(ctx, RenameMove { src: at("bucket", "top"), dst: at("bucket", "t") }).await));
    said.push(told(&storage.delete(ctx, s("bucket"), s("top"), DeleteOptions::default()).await));
    said.push(told(&storage.stat_info_file(ctx, s("bucket"), s("top"), false).await));
    let mut buffer = [0_u8; 4];
    said.push(told(&storage.read_file(ctx, at("bucket", "top"), FileSlice { offset: 0, buf: &mut buffer }, None).await));
    let mut reader: &[u8] = b"data";
    said.push(told(&storage.create_file(ctx, s(""), at("bucket", "c"), FileSource { size: 4, reader: &mut reader }).await));
    said.push(told(&storage.read_file_stream(ctx, at("bucket", "top"), 0, 4).await));
    let mv = RenameMove { src: at("bucket", "top"), dst: at("other", "t") };
    said.push(told(&storage.rename_part(ctx, mv, Vec::new(), s("")).await));
    said.push(told(&storage.read_parts(ctx, s("bucket"), vec![s("up/part.1.meta")]).await));
    said
}

#[tokio::test]
async fn no_call_that_is_ported_is_made_on_a_canceled_context() {
    let pair = filled().await;
    pair.ctx.cancel();
    let old = answers(&*pair.old, &pair.ctx).await;
    let new = answers(&pair.new, &pair.ctx).await;
    assert_eq!(old, new);
    assert!(new.iter().all(|said| said != "ok"));
}
