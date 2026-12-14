use super::*;

/// The file `damaged_files_..` damages: three rows of an integer and a text column.
fn small_file() -> Vec<u8> {
    parquet_file!("message m { REQUIRED INT32 id; REQUIRED BYTE_ARRAY name (UTF8); }", |group| {
        put::<Int32Type>(&mut group, &[1, 2, 3], None, None);
        put::<ByteArrayType>(&mut group, &text(&["alice", "bob", "carol"]), None, None);
    })
}

#[test]
fn a_damaged_file_never_panics_it_is_the_parsing_error_of_the_request_or_ends_the_rows_with_it() {
    let good = small_file();
    let (mut whole, _) = open(good.clone()).unwrap();
    assert_eq!(rows(&mut whole).len(), 3);

    // the decoder of the crate panics on some damaged pages and some damaged footers: the reader answers with an error
    let (mut panicked, mut cut_short, mut failed_later, mut intact) = (0, 0, 0, 0);
    for at in 0..good.len() {
        for value in [0x00u8, 0xff, 0x80, 0x01, 0x7f] {
            let mut damaged = good.clone();
            damaged[at] = value;
            match open(damaged) {
                Err(error) => {
                    assert!(error.to_string().contains("Error parsing Parquet file"), "{error:#}");
                    if format!("{error:#}").contains("damaged file") {
                        panicked += 1;
                    } else {
                        cut_short += 1;
                    }
                }
                Ok((mut reader, _)) => loop {
                    match reader.read_into() {
                        Ok(_) => {}
                        Err(error) if s3lite_errkit::is_stream_end(&error) => {
                            intact += 1;
                            break;
                        }
                        Err(error) => {
                            assert!(error.to_string().contains("Error parsing Parquet file"), "{error:#}");
                            failed_later += 1;
                            break;
                        }
                    }
                },
            }
        }
    }
    assert!(panicked > 0 && cut_short > 0 && failed_later > 0 && intact > 0, "{panicked} {cut_short} {failed_later} {intact}");
}
