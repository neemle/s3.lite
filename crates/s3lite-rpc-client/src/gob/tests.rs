use super::*;
use std::collections::HashMap;

#[test]
fn roundtrip() {
    let mut buffer: Vec<u8> = Vec::new();
    {
        let mut encoder = new_encoder(&mut buffer);
        encoder.encode_value(&HashMap::from([("a".to_string(), vec![1u8, 2])])).unwrap();
        encoder.encode_value(&HashMap::from([("b".to_string(), vec![3u8])])).unwrap();
    }
    let mut decoder = new_decoder(std::io::Cursor::new(buffer));
    let map: HashMap<String, Vec<u8>> = decoder.decode_value().unwrap();
    assert_eq!(map["a"], vec![1, 2]);
    let map: HashMap<String, Vec<u8>> = decoder.decode_value().unwrap();
    assert_eq!(map["b"], vec![3]);
    assert!(decoder.decode_value::<HashMap<String, Vec<u8>>>().is_err());
}
