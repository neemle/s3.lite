//! Parquet input: the rows of the file as records (the parquet reader of the Go reference S3 Select over the `parquet` crate's
//! record API). The whole object is read into memory. Every leaf column of the schema is a field of the record, named by its
//! dotted path in the schema; a value is the plain value of the column, except for what the annotations of the column
//! turn into a timestamp (a DATE, a TIMESTAMP in UTC); a column inside a LIST or a MAP is null, a repeated column is an array.
use crate::internal::s3select::parquet::reader;
use crate::internal::s3select::parquet::errors::err_parquet_parsing_error;
use base64::Engine as _;
use parquet::file::reader::FileReader as _;
use anyhow::anyhow;
use crate::prelude::{Error, Result};

use crate::internal::s3select::json as jsonfmt;
use crate::internal::s3select::jstream;
use crate::internal::s3select::sql;
use ::parquet::basic::{ConvertedType, LogicalType, TimeUnit};
use ::parquet::file::reader::{FileReader as _, SerializedFileReader};
use ::parquet::record::{Field, Row};
use ::parquet::schema::types::BasicTypeInfo;

/// The unit of a timestamp.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    Millis,
    Micros,
    Nanos,
}

impl Unit {
    fn of(unit: &TimeUnit) -> Unit {
        match unit {
            TimeUnit::MILLIS => Unit::Millis,
            TimeUnit::MICROS => Unit::Micros,
            TimeUnit::NANOS => Unit::Nanos,
        }
    }
}

/// What the annotations of a column say its integers mean.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Meaning {
    /// plain numbers
    Plain,
    /// days since the epoch
    Date,
    /// a count of the unit since the epoch, in UTC
    Timestamp(Unit),
}

impl Meaning {
    /// LogicalType annotations if present override the deprecated ConvertedType annotations. Ref:
    /// https://github.com/apache/parquet-format/blob/master/LogicalTypes.md
    /// (The parquet crate derives a logical type of a UTC-less timestamp from the converted type of a legacy
    /// column, so that a converted type is read when the logical type does not say better.)
    fn of(info: &BasicTypeInfo) -> Meaning {
        match info.logical_type_ref() {
            Some(LogicalType::Date) => Meaning::Date,
            // only UTC normalized timestamps are supported, others stay integers
            Some(LogicalType::Timestamp(timestamp)) if timestamp.is_adjusted_to_u_t_c => Meaning::Timestamp(Unit::of(&timestamp.unit)),
            _ => match info.converted_type() {
                ConvertedType::TIMESTAMP_MILLIS => Meaning::Timestamp(Unit::Millis),
                ConvertedType::TIMESTAMP_MICROS => Meaning::Timestamp(Unit::Micros),
                _ => Meaning::Plain,
            },
        }
    }
}

/// A leaf column of the schema.
struct Column {
    /// the dotted path, the name of the field of the record
    name: String,
    path: Vec<String>,
    meaning: Meaning,
}

/// The rows of the file, read ahead: a damaged page keeps failing at the same place, so the first error ends the rows.
type Rows = std::vec::IntoIter<Result<Row>>;

// Reader implements reading records from parquet input.
pub struct Reader {
    closer: Box<dyn crate::internal::s3select::ReadSeekCloser>,
    columns: Vec<Column>,
    rows: Rows,
}

// NewParquetReader creates a Reader from a io.ReadSeekCloser.
pub(crate) fn new_parquet_reader(rsc: Box<dyn crate::internal::s3select::ReadSeekCloser>) -> Result<Reader> {
    let mut rsc = rsc;
    let loaded = std::io::Seek::seek(&mut rsc, std::io::SeekFrom::Start(0))
        .map_err(Error::new)
        .and_then(|_| {
            // Load the whole content (the parquet reader works on an in-memory buffer).
            let mut buffer: Vec<u8> = Vec::new();
            std::io::Read::read_to_end(&mut *rsc, &mut buffer).map_err(Error::new).and_then(|_| load(buffer))
        });
    match loaded {
        Ok((columns, rows)) => Ok(Reader { closer: rsc, columns, rows }),
        Err(error) => Err(err_parquet_parsing_error(error).into()),
    }
}

/// The columns and the rows of a file. The decoder of the `parquet` crate indexes into pages it has not validated, so a
/// damaged file can panic it: that is reported as an error of the request, not a panic of the caller.
fn load(buffer: Vec<u8>) -> Result<(Vec<Column>, Rows)> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read_file(buffer))) {
        Ok(loaded) => loaded,
        Err(_) => Err(anyhow!("parquet: damaged file (a page could not be decoded)")),
    }
}

fn read_file(buffer: Vec<u8>) -> Result<(Vec<Column>, Rows)> {
    SerializedFileReader::new(bytes::Bytes::from(buffer)).map_err(Error::from).and_then(|reader| {
        let columns = reader
            .metadata()
            .file_metadata()
            .schema_descr()
            .columns()
            .iter()
            .map(|column| Column {
                name: column.path().parts().join("."),
                path: column.path().parts().to_vec(),
                meaning: Meaning::of(column.self_type().get_basic_info()),
            })
            .collect();
        reader.get_row_iter(None).map_err(Error::from).map(|iter| {
            let mut rows = Vec::new();
            for row in iter {
                let failed = row.is_err();
                rows.push(row.map_err(Error::from));
                if failed {
                    break;
                }
            }
            (columns, rows.into_iter())
        })
    })
}

impl Reader {
    pub(crate) fn close(&mut self) -> Result<()> {
        self.closer.close()
    }

    // Read returns io.EOF (as an anyhow error, see s3lite_rt::io::EOF) at end of input.
    pub(crate) fn read_into(&mut self) -> Result<Box<dyn sql::Record>> {
        let row = match self.rows.next() {
            Some(Ok(row)) => row,
            Some(Err(error)) => return Err(err_parquet_parsing_error(error).into()),
            None => return Err(Error::new(s3lite_errkit::StreamEnd)),
        };

        // every column in schema order, null for the columns the row has no value for
        let mut kvs = jstream::KVS::default();
        for column in &self.columns {
            let value = column.path.split_first().and_then(|(first, rest)| field_of(&row, first, rest)).map_or(serde_json::Value::Null, |field| convert(field, column.meaning));
            kvs.0.push(jstream::KV { key: column.name.clone(), value });
        }

        let mut record = Box::<jsonfmt::Record>::default();
        record.select_format = sql::SELECT_FMT_PARQUET;
        record.kvs = kvs;
        Ok(record)
    }
}

/// The field of the leaf at the path `first` and `rest`: down through the groups of the row.
fn field_of<'row>(row: &'row Row, first: &str, rest: &[String]) -> Option<&'row Field> {
    row.get_column_iter().find(|(name, _)| name.as_str() == first).and_then(|(_, field)| match (field, rest.split_first()) {
        (field, None) => Some(field),
        (Field::Group(group), Some((next, deeper))) => field_of(group, next, deeper),
        _ => None,
    })
}

/// The value of a field. The integers are what `meaning` says they are; the unsigned ones wrap like the Go reader's.
fn convert(field: &Field, meaning: Meaning) -> serde_json::Value {
    match field {
        Field::Bool(flag) => serde_json::Value::Bool(*flag),
        Field::Byte(value) => day_or_number(i64::from(*value), meaning),
        Field::Short(value) => day_or_number(i64::from(*value), meaning),
        Field::Int(value) => day_or_number(i64::from(*value), meaning),
        Field::UByte(value) => day_or_number(i64::from(*value), meaning),
        Field::UShort(value) => day_or_number(i64::from(*value), meaning),
        Field::UInt(value) => day_or_number(i64::from(*value as i32), meaning),
        Field::Date(days) => day_or_number(i64::from(*days), meaning),
        Field::Long(value) | Field::TimestampMillis(value) | Field::TimestampMicros(value) => time_or_number(*value, meaning),
        Field::ULong(value) => time_or_number(*value as i64, meaning),
        Field::Float(value) => float(f64::from(*value)),
        Field::Double(value) => float(*value),
        Field::Str(text) => serde_json::Value::String(text.clone()),
        Field::Bytes(bytes) => serde_json::Value::String(String::from_utf8_lossy(bytes.data()).into_owned()),
        Field::Decimal(decimal) => serde_json::Value::String(String::from_utf8_lossy(decimal.data()).into_owned()),
        Field::ListInternal(list) => serde_json::Value::Array(list.elements().iter().map(|element| convert(element, Meaning::Plain)).collect()),
        // nulls, groups and maps inside lists
        _ => serde_json::Value::Null,
    }
}

fn float(value: f64) -> serde_json::Value {
    serde_json::Number::from_f64(value).map_or(serde_json::Value::Null, serde_json::Value::Number)
}

// an INT32 column: a DATE annotation makes it a timestamp (days since the epoch), otherwise it stays an integer
fn day_or_number(value: i64, meaning: Meaning) -> serde_json::Value {
    match (meaning, chrono::Duration::try_days(value)) {
        (Meaning::Date, Some(days)) => timestamp_after_epoch(days).unwrap_or_else(|| serde_json::Value::from(value)),
        _ => serde_json::Value::from(value),
    }
}

// an INT64 column: a timestamp annotation makes it a timestamp, otherwise it stays an integer
fn time_or_number(value: i64, meaning: Meaning) -> serde_json::Value {
    let duration = match meaning {
        Meaning::Timestamp(Unit::Millis) => chrono::Duration::try_milliseconds(value),
        Meaning::Timestamp(Unit::Micros) => Some(chrono::Duration::microseconds(value)),
        Meaning::Timestamp(Unit::Nanos) => Some(chrono::Duration::nanoseconds(value)),
        _ => None,
    };
    duration.and_then(timestamp_after_epoch).unwrap_or_else(|| serde_json::Value::from(value))
}

// the timestamp (since the epoch) after `duration`, in the SQL timestamp format; None beyond the years a timestamp has
fn timestamp_after_epoch(duration: chrono::Duration) -> Option<serde_json::Value> {
    let epoch = chrono::DateTime::UNIX_EPOCH;
    let at = epoch.checked_add_signed(duration)?.fixed_offset();
    Some(serde_json::Value::String(sql::format_sql_timestamp(at)))
}
