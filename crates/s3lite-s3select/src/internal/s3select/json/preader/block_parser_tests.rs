use super::*;

#[test]
fn a_pooled_destination_does_not_carry_rows_into_the_next_json_block() {
    let (_, input_rx) = crossbeam_channel::bounded(1);
    let parser = BlockParser {
        input_rx,
        buffer_pool: Arc::new(bpool::Pool::default()),
        kv_dst_pool: Arc::new(bpool::Pool::default()),
    };
    let (previous, error) = parser.parse_block(b"{\"sku\":\"A-1\"}\n".repeat(1001));
    assert!(error.is_none());
    assert_eq!(previous.len(), 1001);
    parser.kv_dst_pool.put(previous);

    let (next, error) = parser.parse_block(b"{\"sku\":\"C-3\"}\n".to_vec());
    assert!(error.is_none());
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].marshal_json(), br#"{"sku":"C-3"}"#);
}
