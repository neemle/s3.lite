//! Parquet input of every column type, with the server switch on (`S3LITE_API_SELECT_PARQUET=on`): what the annotations
//! of a column turn its values into. The engine reads the switch once per process, so this is a test binary of its own.
#[path = "it/support.rs"]
#[allow(dead_code)] // the shared harness serves several test binaries, each uses part of it
mod support;

use parquet::data_type::{BoolType, ByteArray, ByteArrayType, DataType, DoubleType, FixedLenByteArray, FixedLenByteArrayType, FloatType, Int32Type, Int64Type};
use parquet::file::{
    properties::WriterProperties,
    writer::{SerializedFileWriter, SerializedRowGroupWriter},
};
use parquet::schema::parser::parse_message_type;
use std::sync::{Arc, Once};
use support::{request, run, CSV_OUT};

fn switch_on() {
    static ONCE: Once = Once::new();
    // FIXME: Audit that the environment access only happens in single-threaded code.
    ONCE.call_once(|| unsafe { std::env::set_var("S3LITE_API_SELECT_PARQUET", "on") });
}

type Group<'a, 'b> = SerializedRowGroupWriter<'a, &'b mut Vec<u8>>;

/// A parquet file of one row group: `fill` writes the columns of the schema in order.
fn write_file(schema: &str, fill: impl FnOnce(&mut Group<'_, '_>)) -> Vec<u8> {
    let schema = Arc::new(parse_message_type(schema).unwrap());
    let mut buffer = Vec::new();
    let mut writer = SerializedFileWriter::new(&mut buffer, schema, Arc::new(WriterProperties::builder().build())).unwrap();
    let mut group = writer.next_row_group().unwrap();
    fill(&mut group);
    group.close().unwrap();
    writer.close().unwrap();
    buffer
}

fn column<T: DataType>(group: &mut Group<'_, '_>, values: &[T::T], definition: Option<&[i16]>, repetition: Option<&[i16]>) {
    let mut writer = group.next_column().unwrap().unwrap();
    writer.typed::<T>().write_batch(values, definition, repetition).unwrap();
    writer.close().unwrap();
}

fn texts(values: &[&str]) -> Vec<ByteArray> {
    values.iter().map(|text| ByteArray::from(*text)).collect()
}

async fn rows_of(object: &[u8]) -> String {
    switch_on();
    let outcome = run(object, &request("select * from s3object", "<Parquet/>", "<JSON/>")).await;
    assert_eq!(outcome.stream_error, None);
    assert_eq!(outcome.request_error, None);
    outcome.records
}

#[tokio::test]
async fn every_scalar_type_is_read() {
    let schema = "message m {
        REQUIRED BOOLEAN flag; REQUIRED INT32 small (INT_8); REQUIRED INT32 medium (INT_16); REQUIRED INT32 plain;
        REQUIRED INT32 ubyte (UINT_8); REQUIRED INT32 ushort (UINT_16); REQUIRED INT32 uint (UINT_32); REQUIRED INT64 long;
        REQUIRED INT64 ulong (UINT_64); REQUIRED FLOAT f; REQUIRED DOUBLE d; REQUIRED BYTE_ARRAY text (UTF8); REQUIRED BYTE_ARRAY raw;
        REQUIRED FIXED_LEN_BYTE_ARRAY (3) fixed;
    }";
    let object = write_file(schema, |group| {
        column::<BoolType>(group, &[true], None, None);
        column::<Int32Type>(group, &[-5], None, None);
        column::<Int32Type>(group, &[300], None, None);
        column::<Int32Type>(group, &[70_000], None, None);
        column::<Int32Type>(group, &[200], None, None);
        column::<Int32Type>(group, &[60_000], None, None);
        column::<Int32Type>(group, &[5], None, None);
        column::<Int64Type>(group, &[5_000_000_000], None, None);
        column::<Int64Type>(group, &[7], None, None);
        column::<FloatType>(group, &[1.5], None, None);
        column::<DoubleType>(group, &[2.25], None, None);
        column::<ByteArrayType>(group, &texts(&["h\u{e9}llo"]), None, None);
        column::<ByteArrayType>(group, &texts(&["abc"]), None, None);
        column::<FixedLenByteArrayType>(group, &[FixedLenByteArray::from(ByteArray::from("xyz"))], None, None);
    });
    assert_eq!(
        rows_of(&object).await,
        "{\"flag\":true,\"small\":-5,\"medium\":300,\"plain\":70000,\"ubyte\":200,\"ushort\":60000,\"uint\":5,\"long\":5000000000,\"ulong\":7,\"f\":1.5,\"d\":2.25,\"text\":\"h\u{e9}llo\",\"raw\":\"abc\",\"fixed\":\"xyz\"}\n"
    );
}

#[tokio::test]
async fn numbers_that_are_not_finite_are_null() {
    let object = write_file("message m { REQUIRED FLOAT f; REQUIRED DOUBLE d; }", |group| {
        column::<FloatType>(group, &[f32::INFINITY], None, None);
        column::<DoubleType>(group, &[f64::NAN], None, None);
    });
    assert_eq!(rows_of(&object).await, "{\"f\":null,\"d\":null}\n");
}

#[tokio::test]
async fn dates_and_timestamps_in_utc_are_written_as_sql_timestamps() {
    let schema = "message m {
        REQUIRED INT32 day (DATE); REQUIRED INT64 millis (TIMESTAMP(MILLIS,true)); REQUIRED INT64 micros (TIMESTAMP(MICROS,true));
        REQUIRED INT64 nanos (TIMESTAMP(NANOS,true)); REQUIRED INT64 plain_long;
        REQUIRED INT64 old_millis (TIMESTAMP_MILLIS); REQUIRED INT64 old_micros (TIMESTAMP_MICROS); REQUIRED INT32 plain_day;
    }";
    let object = write_file(schema, |group| {
        column::<Int32Type>(group, &[18262, 18263], None, None);
        column::<Int64Type>(group, &[1_577_836_800_000, 1_577_934_245_678], None, None);
        column::<Int64Type>(group, &[1_577_836_800_000_000, 1_577_934_245_678_000], None, None);
        column::<Int64Type>(group, &[1_577_836_800_000_000_000, 1_577_934_245_678_000_000], None, None);
        column::<Int64Type>(group, &[1_577_836_800_000, 5], None, None);
        column::<Int64Type>(group, &[1_577_836_800_000, 1_577_934_245_678], None, None);
        column::<Int64Type>(group, &[1_577_836_800_000_000, 1_577_934_245_678_000], None, None);
        column::<Int32Type>(group, &[18262, 1], None, None);
    });
    let expected = "{\"day\":\"2020T\",\"millis\":\"2020T\",\"micros\":\"2020T\",\"nanos\":\"2020T\",\"plain_long\":1577836800000,\"old_millis\":\"2020T\",\"old_micros\":\"2020T\",\"plain_day\":18262}\n\
        {\"day\":\"2020-01-02T\",\"millis\":\"2020-01-02T03:04:05.678Z\",\"micros\":\"2020-01-02T03:04:05.678Z\",\"nanos\":\"2020-01-02T03:04:05.678Z\",\"plain_long\":5,\"old_millis\":\"2020-01-02T03:04:05.678Z\",\"old_micros\":\"2020-01-02T03:04:05.678Z\",\"plain_day\":1}\n";
    assert_eq!(rows_of(&object).await, expected);
}

#[tokio::test]
async fn a_timestamp_beyond_the_years_a_timestamp_has_stays_a_number() {
    let object = write_file("message m { REQUIRED INT64 t (TIMESTAMP(MILLIS,true)); REQUIRED INT32 d (DATE); }", |group| {
        column::<Int64Type>(group, &[i64::MAX], None, None);
        column::<Int32Type>(group, &[i32::MAX], None, None);
    });
    assert_eq!(rows_of(&object).await, "{\"t\":9223372036854775807,\"d\":2147483647}\n");
}

#[tokio::test]
async fn groups_are_flattened_optional_values_may_be_null_and_repeated_ones_are_arrays() {
    let schema = "message m {
        REQUIRED GROUP g { REQUIRED INT32 a; REQUIRED BYTE_ARRAY b (UTF8); }
        OPTIONAL INT32 o;
        REPEATED INT32 r;
        REQUIRED GROUP l (LIST) { REPEATED GROUP list { REQUIRED INT32 element; } }
        REQUIRED GROUP m (MAP) { REPEATED GROUP key_value { REQUIRED BYTE_ARRAY key (UTF8); REQUIRED INT32 value; } }
    }";
    let object = write_file(schema, |group| {
        column::<Int32Type>(group, &[1], None, None);
        column::<ByteArrayType>(group, &texts(&["x"]), None, None);
        column::<Int32Type>(group, &[], Some(&[0]), None);
        column::<Int32Type>(group, &[7, 8, 9], Some(&[1, 1, 1]), Some(&[0, 1, 1]));
        column::<Int32Type>(group, &[1, 2], Some(&[1, 1]), Some(&[0, 1]));
        column::<ByteArrayType>(group, &texts(&["k"]), Some(&[1]), Some(&[0]));
        column::<Int32Type>(group, &[10], Some(&[1]), Some(&[0]));
    });
    assert_eq!(
        rows_of(&object).await,
        "{\"g.a\":1,\"g.b\":\"x\",\"o\":null,\"r\":[7,8,9],\"l.list.element\":null,\"m.key_value.key\":null,\"m.key_value.value\":null}\n"
    );
}

#[tokio::test]
async fn a_file_without_rows_has_no_records() {
    let object = write_file("message m { REQUIRED INT32 id; }", |group| column::<Int32Type>(group, &[], None, None));
    assert_eq!(rows_of(&object).await, "");
}

#[tokio::test]
async fn a_parquet_object_cannot_be_read_through_a_scan_range() {
    switch_on();
    let object = write_file("message m { REQUIRED INT32 id; }", |group| column::<Int32Type>(group, &[1], None, None));
    for range in ["<End>5</End>", "<Start>1</Start><End>5</End>", "<Start>0</Start><End>5</End>"] {
        let body = request("select * from s3object", "<Parquet/>", CSV_OUT)
            .replace("</SelectObjectContentRequest>", &format!("<ScanRange>{range}</ScanRange></SelectObjectContentRequest>"));
        let outcome = run(&object, &body).await;
        assert_eq!(outcome.request_error.unwrap().1, "parquet format does not support offsets", "{range}");
    }
}

#[tokio::test]
async fn a_decimal_and_a_timestamp_that_is_not_in_utc_are_read_as_what_they_are_stored_as() {
    let schema = "message m { REQUIRED INT32 amount (DECIMAL(9,2)); REQUIRED INT64 local (TIMESTAMP(MILLIS,false)); }";
    let object = write_file(schema, |group| {
        column::<Int32Type>(group, &[1234], None, None);
        column::<Int64Type>(group, &[86_400_000], None, None);
    });
    assert_eq!(rows_of(&object).await, "{\"amount\":\"\\u0000\\u0000\\u0004\u{fffd}\",\"local\":\"1970-01-02T\"}\n");
}
