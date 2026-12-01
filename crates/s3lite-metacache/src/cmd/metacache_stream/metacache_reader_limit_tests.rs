use crate::cmd::{BytesBufferWriter, ListPathOptions, MetaCacheEntry, new_metacache_reader, new_metacache_writer};
use std::io::Cursor;

#[tokio::test]
async fn a_buffered_first_entry_honors_the_non_recursive_page_limit() {
    let sink = BytesBufferWriter::default();
    let mut writer = new_metacache_writer(Box::new(sink.clone()), 0);
    let directory = |name: &str| MetaCacheEntry { name: name.into(), ..Default::default() };
    writer.write(vec![directory("reports/april/"), directory("reports/may/")]).await.unwrap();
    writer.close().await.unwrap();
    let data = sink.0.lock().unwrap().clone();

    let mut reader = new_metacache_reader(Box::new(Cursor::new(data)));
    let options = ListPathOptions {
        prefix: "reports/".into(), separator: "/".into(), include_directories: true, limit: 1,
        ..Default::default()
    };
    let (page, error) = reader.filter(options);
    assert_eq!(page.entries.names(), ["reports/april/"]);
    assert!(error.is_none(), "a second entry is available for the next page");
    assert_eq!(reader.next().unwrap().name, "reports/may/");
}
