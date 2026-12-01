use super::*;

#[test]
fn a_pooled_destination_does_not_carry_rows_into_the_next_csv_block() {
    let (_, input_rx) = crossbeam_channel::bounded(1);
    let parser = BlockParser {
        input_rx,
        buffer_pool: Arc::new(bpool::Pool::default()),
        csv_dst_pool: Arc::new(bpool::Pool::default()),
        new_reader: Arc::new(crate::vendor::csvparser::new_reader),
    };
    let (previous, error) = parser.parse_block(b"A-1,14\n".repeat(1001));
    assert!(error.is_none());
    assert_eq!(previous.len(), 1001);
    parser.csv_dst_pool.put(previous);

    let (next, error) = parser.parse_block(b"C-3,18\n".to_vec());
    assert!(error.is_none());
    assert_eq!(next, [["C-3", "18"]]);
}
