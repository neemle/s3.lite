//! vendor shim `parquetgo` (owner: G3) -- github.com/fraugster/parquet-go (FileReader / NextRow / Columns) over
//! the `parquet` crate (v53) record API. The whole input is read into memory; nested groups are flattened to
//! "a.b.c" column names (like parquet-go FlatName); lists/maps are surfaced as `Value::Array` / `Value::Map`.
//! TODO(port): raw physical values (INT96, unsigned ints, decimals) go through the high-level Row API conversions.
#![warn(unused_must_use)]
use crate::prelude::*;
use crate::internal::s3select::sql;
use ::parquet::file::reader::{FileReader as PqFileReader, SerializedFileReader};
use ::parquet::record::{Field, Row};

/// The generated thrift types (`github.com/fraugster/parquet-go/parquet`) that callers inspect.
pub mod parquet {
    

    pub(crate) type ConvertedType = i32;
    pub(crate) const CONVERTED_TYPE_DATE: ConvertedType = 6;
    pub(crate) const CONVERTED_TYPE_TIMESTAMP_MILLIS: ConvertedType = 9;
    pub(crate) const CONVERTED_TYPE_TIMESTAMP_MICROS: ConvertedType = 10;

    /// TimeUnit union.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub(crate) struct TimeUnit {
        pub kind: i32, // 0 = none, 1 = MILLIS, 2 = MICROS, 3 = NANOS
    }
    impl TimeUnit {
        pub(crate) fn is_set_millis(&self) -> bool { self.kind == 1 }
        pub(crate) fn is_set_micros(&self) -> bool { self.kind == 2 }
        pub(crate) fn is_set_nanos(&self) -> bool { self.kind == 3 }
    }

    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub(crate) struct TimestampType {
        pub is_adjusted_to_utc: bool,
        pub unit: TimeUnit,
    }

    /// LogicalType union (only the members callers look at).
    #[derive(Debug, Clone, Default)]
    pub(crate) struct LogicalType {
        pub date: bool,
        pub timestamp: Option<TimestampType>,
    }
    impl LogicalType {
        pub(crate) fn is_set_date(&self) -> bool { self.date }
        pub(crate) fn get_timestamp(&self) -> Option<TimestampType> { self.timestamp }
    }

    /// SchemaElement - leaf column annotations.
    #[derive(Debug, Clone, Default)]
    pub(crate) struct SchemaElement {
        pub converted_type: Option<ConvertedType>,
        pub logical_type: Option<LogicalType>,
    }
    impl SchemaElement {
        pub(crate) fn get_logical_type(&self) -> Option<LogicalType> { self.logical_type.clone() }
        pub(crate) fn get_converted_type(&self) -> ConvertedType { self.converted_type.unwrap_or(0) }
    }
}

/// Value is a decoded cell value (parquet-go returns interface{}: []byte, bool, int32, int64, [12]byte, float32, float64, ...).
#[derive(Debug, Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Int32(i32),
    Int64(i64),
    Int96([u8; 12]),
    Float32(f32),
    Float64(f64),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    Map(Vec<(Value, Value)>),
}

impl Value {
    /// Generic conversion into the s3select `sql.any` representation (no annotations applied).
    pub(crate) fn to_any(&self) -> sql::Any {
        match self {
            Value::Null => None,
            Value::Bool(flag) => Some(Arc::new(*flag)),
            Value::Int32(value) => Some(Arc::new(*value as i64)),
            Value::Int64(value) => Some(Arc::new(*value)),
            Value::Int96(value) => Some(Arc::new(String::from_utf8_lossy(&value[..]).into_owned())),
            Value::Float32(value) => Some(Arc::new(*value as f64)),
            Value::Float64(value) => Some(Arc::new(*value)),
            Value::Bytes(value) => Some(Arc::new(String::from_utf8_lossy(value).into_owned())),
            Value::Array(vs) => {
                let items: Vec<sql::Any> = vs.iter().map(Value::to_any).collect();
                Some(Arc::new(items))
            }
            Value::Map(kv) => {
                let entries: Vec<(sql::Any, sql::Any)> = kv.iter().map(|(k, value)| (k.to_any(), value.to_any())).collect();
                Some(Arc::new(entries))
            }
        }
    }
}

/// Column describes a leaf column of the schema.
#[derive(Debug, Clone)]
pub(crate) struct Column {
    flat_name: String,
    element: Option<parquet::SchemaElement>,
}

impl Column {
    /// FlatName returns the dotted path of the column.
    pub(crate) fn flat_name(&self) -> String {
        self.flat_name.clone()
    }
    /// Element returns the schema element (annotations) of the column.
    pub(crate) fn element(&self) -> Option<&parquet::SchemaElement> {
        self.element.as_ref()
    }
}

/// FileReader is used to read data from a parquet file.
pub(crate) struct FileReader {
    columns: Vec<Column>,
    rows: std::vec::IntoIter<Result<HashMap<String, Value>>>,
}

/// NewFileReaderFromBytes decodes the whole file. The decoder of the `parquet` crate indexes into pages it has not
/// validated, so a damaged file can panic it: that is reported as an error of the request, not a panic of the caller.
pub(crate) fn new_file_reader_from_bytes(buffer: Vec<u8>) -> Result<FileReader> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load_file(buffer))) {
        Ok(reader) => reader,
        Err(_) => Err(anyhow!("parquet: damaged file (a page could not be decoded)")),
    }
}

fn load_file(buffer: Vec<u8>) -> Result<FileReader> {
    let reader = SerializedFileReader::new(Bytes::from(buffer))?;
    let md = reader.metadata();
    let descr = md.file_metadata().schema_descr();
    let columns = descr.columns().iter().map(column_of).collect();
    let out = scan_rows(&reader)?;
    Ok(FileReader { columns, rows: out.into_iter() })
}

fn column_of(column: &::parquet::schema::types::ColumnDescPtr) -> Column {
    let flat = column.path().parts().join(".");
    let schema_type = column.self_type();
    let info = schema_type.get_basic_info();
    let ct: Option<i32> = {
        let ct = info.converted_type();
        if ct == ::parquet::basic::ConvertedType::NONE { None } else { Some(converted_type_num(ct)) }
    };
    let lt = info.logical_type_ref().and_then(convert_logical);
    Column { flat_name: flat, element: Some(parquet::SchemaElement { converted_type: ct, logical_type: lt }) }
}

// scanRows reads and flattens all the rows.
fn scan_rows(reader: &SerializedFileReader<Bytes>) -> Result<Vec<Result<HashMap<String, Value>>>> {
    let mut out: Vec<Result<HashMap<String, Value>>> = Vec::new();
    for row in reader.get_row_iter(None)? {
        match row {
            Ok(row) => {
                let mut map = HashMap::new();
                flatten_row("", &row, &mut map);
                out.push(Ok(map));
            }
            // a damaged page keeps failing at the same place: the first error ends the scan (the iterator
            // would otherwise yield it forever and the loop would grow `out` until the process runs out of memory)
            Err(error) => {
                out.push(Err(error.into()));
                break;
            }
        }
    }
    Ok(out)
}

impl FileReader {
    /// Columns returns the leaf columns of the schema.
    pub(crate) fn columns(&self) -> Vec<Column> {
        self.columns.clone()
    }

    /// NextRow reads the next row as a map flatName -> value; at the end returns io.EOF.
    pub(crate) fn next_row(&mut self) -> Result<HashMap<String, Value>> {
        match self.rows.next() {
            Some(row) => row,
            None => Err(anyhow::Error::new(s3lite_errkit::StreamEnd)),
        }
    }

}

fn flatten_row(prefix: &str, row: &Row, out: &mut HashMap<String, Value>) {
    for (name, field) in row.get_column_iter() {
        let key = if prefix.is_empty() { name.clone() } else { format!("{prefix}.{name}") };
        match field {
            Field::Group(group) => flatten_row(&key, group, out),
            f => {
                out.insert(key, convert_field(f));
            }
        }
    }
}

fn convert_field(f: &Field) -> Value {
    match f {
        Field::Null => Value::Null,
        Field::Bool(flag) => Value::Bool(*flag),
        Field::Byte(value) => Value::Int32(*value as i32),
        Field::Short(value) => Value::Int32(*value as i32),
        Field::Int(value) => Value::Int32(*value),
        Field::Long(value) => Value::Int64(*value),
        Field::UByte(value) => Value::Int32(*value as i32),
        Field::UShort(value) => Value::Int32(*value as i32),
        Field::UInt(value) => Value::Int32(*value as i32),
        Field::ULong(value) => Value::Int64(*value as i64),
        Field::Float(value) => Value::Float32(*value),
        Field::Double(value) => Value::Float64(*value),
        Field::Str(text) => Value::Bytes(text.as_bytes().to_vec()),
        Field::Bytes(bytes) => Value::Bytes(bytes.data().to_vec()),
        Field::Date(date) => Value::Int32(*date),
        Field::TimestampMillis(time) => Value::Int64(*time),
        Field::TimestampMicros(time) => Value::Int64(*time),
        Field::Decimal(decimal) => Value::Bytes(decimal.data().to_vec()),
        Field::Group(group) => {
            let mut map = HashMap::new();
            flatten_row("", group, &mut map);
            Value::Array(map.into_values().collect())
        }
        Field::ListInternal(list) => Value::Array(list.elements().iter().map(convert_field).collect()),
        Field::MapInternal(map) => Value::Map(map.entries().iter().map(|(k, value)| (convert_field(k), convert_field(value))).collect()),
        _ => Value::Null,
    }
}

fn convert_logical(logical: &::parquet::basic::LogicalType) -> Option<parquet::LogicalType> {
    use ::parquet::basic::LogicalType as ParquetLogical;
    match logical {
        ParquetLogical::Date => Some(parquet::LogicalType { date: true, ..Default::default() }),
        ParquetLogical::String => Some(parquet::LogicalType::default()),
        ParquetLogical::Timestamp(ts) => {
            use ::parquet::basic::TimeUnit as ParquetUnit;
            let kind = match ts.unit {
                ParquetUnit::MILLIS => 1,
                ParquetUnit::MICROS => 2,
                ParquetUnit::NANOS => 3,
            };
            Some(parquet::LogicalType { timestamp: Some(parquet::TimestampType { is_adjusted_to_utc: ts.is_adjusted_to_u_t_c, unit: parquet::TimeUnit { kind } }), ..Default::default() })
        }
        _ => None,
    }
}

fn converted_type_num(ct: ::parquet::basic::ConvertedType) -> i32 {
    use ::parquet::basic::ConvertedType as ParquetConverted;
    match ct {
        ParquetConverted::NONE => 0,
        ParquetConverted::UTF8 => 0,
        ParquetConverted::MAP => 1,
        ParquetConverted::MAP_KEY_VALUE => 2,
        ParquetConverted::LIST => 3,
        ParquetConverted::ENUM => 4,
        ParquetConverted::DECIMAL => 5,
        ParquetConverted::DATE => 6,
        ParquetConverted::TIME_MILLIS => 7,
        ParquetConverted::TIME_MICROS => 8,
        ParquetConverted::TIMESTAMP_MILLIS => 9,
        ParquetConverted::TIMESTAMP_MICROS => 10,
        ParquetConverted::UINT_8 => 11,
        ParquetConverted::UINT_16 => 12,
        ParquetConverted::UINT_32 => 13,
        ParquetConverted::UINT_64 => 14,
        ParquetConverted::INT_8 => 15,
        ParquetConverted::INT_16 => 16,
        ParquetConverted::INT_32 => 17,
        ParquetConverted::INT_64 => 18,
        ParquetConverted::JSON => 19,
        ParquetConverted::BSON => 20,
        ParquetConverted::INTERVAL => 21,
    }
}
