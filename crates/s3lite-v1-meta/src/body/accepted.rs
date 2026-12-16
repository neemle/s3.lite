//! Which version bodies the server's decoder takes, and the error it reports for any other. The tables mirror its field
//! types: every field it knows is type-checked, whatever the type of the version says; unknown fields and the bytes behind
//! the map are ignored.
use anyhow::Result;
use s3lite_msgp as msgp;

/// The name of the record a version of the first form keeps for the vendor that wrote it.
const SECTION: &str = "";

type Reader = for<'record> fn(&'record [u8]) -> Result<&'record [u8]>;

#[derive(Clone, Copy)]
enum Shape {
    Leaf(Reader),
    Array(&'static Shape),
    Map(&'static Shape),
    Nilable(&'static Shape),
    Record(&'static [Field]),
}

struct Field {
    name: &'static str,
    shape: Shape,
    context: &'static [&'static str],
}

macro_rules! field {
    ($name:expr, $shape:expr, $context:expr) => {
        Field {
            name: $name,
            shape: $shape,
            context: $context,
        }
    };
}

fn after<'record, T>(read: Result<(T, &'record [u8])>) -> Result<&'record [u8]> {
    read.map(|(_, rest)| rest)
}

fn int(bytes: &[u8]) -> Result<&[u8]> {
    after(msgp::read_int_bytes(bytes))
}

fn int64(bytes: &[u8]) -> Result<&[u8]> {
    after(msgp::read_int64_bytes(bytes))
}

fn uint8(bytes: &[u8]) -> Result<&[u8]> {
    after(msgp::read_uint8_bytes(bytes))
}

fn uint32(bytes: &[u8]) -> Result<&[u8]> {
    after(msgp::read_uint32_bytes(bytes))
}

fn uint64(bytes: &[u8]) -> Result<&[u8]> {
    after(msgp::read_uint64_bytes(bytes))
}

fn uint(bytes: &[u8]) -> Result<&[u8]> {
    after(msgp::read_uint_bytes(bytes))
}

fn boolean(bytes: &[u8]) -> Result<&[u8]> {
    after(msgp::read_bool_bytes(bytes))
}

fn text(bytes: &[u8]) -> Result<&[u8]> {
    after(msgp::read_string_bytes(bytes))
}

fn blob(bytes: &[u8]) -> Result<&[u8]> {
    after(msgp::read_bytes_bytes(bytes))
}

fn id(bytes: &[u8]) -> Result<&[u8]> {
    msgp::read_exact_bytes(bytes, &mut [0; 16])
}

fn time(bytes: &[u8]) -> Result<&[u8]> {
    after(msgp::read_wire_time_bytes(bytes))
}

const INT: Shape = Shape::Leaf(int);
const INT64: Shape = Shape::Leaf(int64);
const UINT8: Shape = Shape::Leaf(uint8);
const UINT32: Shape = Shape::Leaf(uint32);
const UINT64: Shape = Shape::Leaf(uint64);
const UINT: Shape = Shape::Leaf(uint);
const BOOL: Shape = Shape::Leaf(boolean);
const TEXT: Shape = Shape::Leaf(text);
const BLOB: Shape = Shape::Leaf(blob);
const ID: Shape = Shape::Leaf(id);
const TIME: Shape = Shape::Leaf(time);
const TEXTS: Shape = Shape::Array(&TEXT);
const INTS: Shape = Shape::Array(&INT64);
const TEXT_MAP: Shape = Shape::Map(&TEXT);
const BLOB_MAP: Shape = Shape::Map(&BLOB);

const OBJECT: Shape = Shape::Record(&[
    field!("ID", ID, &["VersionID"]),
    field!("DDir", ID, &["DataDir"]),
    field!("EcAlgo", UINT8, &["ErasureAlgo", "ErasureAlgorithm"]),
    field!("EcM", INT, &["ErasureM"]),
    field!("EcN", INT, &["ErasureN"]),
    field!("EcBSize", INT64, &["ErasureBlockSize"]),
    field!("EcIndex", INT, &["ErasureIndex"]),
    field!("EcDist", Shape::Array(&UINT8), &["ErasureDist"]),
    field!("CSumAlgo", UINT8, &["ChecksumAlgo", "BitrotChecksumAlgo"]),
    field!("PartNums", Shape::Array(&INT), &["PartNumbers"]),
    field!("PartETags", Shape::Nilable(&TEXTS), &["PartETags"]),
    field!("PartSizes", INTS, &["PartSizes"]),
    field!("PartASizes", Shape::Nilable(&INTS), &["PartActualSizes"]),
    field!("PartIdx", Shape::Array(&BLOB), &["PartIndices"]),
    field!("Size", INT64, &["Size"]),
    field!("MTime", INT64, &["ModTime"]),
    field!("MetaSys", Shape::Nilable(&BLOB_MAP), &["MetaSys"]),
    field!("MetaUsr", Shape::Nilable(&TEXT_MAP), &["MetaUser"]),
]);

const MARKER: Shape = Shape::Record(&[
    field!("ID", ID, &["VersionID"]),
    field!("MTime", INT64, &["ModTime"]),
    field!("MetaSys", BLOB_MAP, &["MetaSys"]),
]);

const STAT: Shape = Shape::Record(&[
    field!("Size", INT64, &["Size"]),
    field!("ModTime", TIME, &["ModTime"]),
    field!("Name", TEXT, &["Name"]),
    field!("Dir", BOOL, &["Dir"]),
    field!("Mode", UINT32, &["Mode"]),
]);

const CHECKSUM: Shape = Shape::Record(&[
    field!("PartNumber", INT, &["PartNumber"]),
    field!("Algorithm", UINT, &["Algorithm"]),
    field!("Hash", BLOB, &["Hash"]),
]);

const ERASURE: Shape = Shape::Record(&[
    field!("Algorithm", TEXT, &["Algorithm"]),
    field!("DataBlocks", INT, &["DataBlocks"]),
    field!("ParityBlocks", INT, &["ParityBlocks"]),
    field!("BlockSize", INT64, &["BlockSize"]),
    field!("Index", INT, &["Index"]),
    field!("Distribution", Shape::Array(&INT), &["Distribution"]),
    field!("Checksums", Shape::Array(&CHECKSUM), &["Checksums"]),
]);

const PART: Shape = Shape::Record(&[
    field!("e", TEXT, &["ETag"]),
    field!("n", INT, &["Number"]),
    field!("s", INT64, &["Size"]),
    field!("as", INT64, &["ActualSize"]),
    field!("mt", TIME, &["ModTime"]),
    field!("i", BLOB, &["Index"]),
    field!("crc", TEXT_MAP, &["Checksums"]),
    field!("err", TEXT, &["Error"]),
]);

const RELEASE: Shape = Shape::Record(&[field!("Release", TEXT, &["Release"])]);

const FIRST_FORM: Shape = Shape::Record(&[
    field!("Version", TEXT, &["Version"]),
    field!("Format", TEXT, &["Format"]),
    field!("Stat", STAT, &["Stat"]),
    field!("Erasure", ERASURE, &["Erasure"]),
    field!(SECTION, RELEASE, &[]),
    field!("Meta", TEXT_MAP, &["Meta"]),
    field!("Parts", Shape::Array(&PART), &["Parts"]),
    field!("VersionID", TEXT, &["VersionID"]),
    field!("DataDir", TEXT, &["DataDir"]),
]);

const VERSION: Shape = Shape::Record(&[
    field!("Type", UINT8, &["VersionType", "Type"]),
    field!("V1Obj", Shape::Nilable(&FIRST_FORM), &["ObjectV1"]),
    field!("V2Obj", Shape::Nilable(&OBJECT), &["ObjectV2"]),
    field!("DelObj", Shape::Nilable(&MARKER), &["DeleteMarker"]),
    field!("v", UINT64, &["WrittenByVersion"]),
]);

struct Check<'name> {
    section: &'name str,
}

impl Check<'_> {
    fn value<'record>(&self, shape: Shape, bytes: &'record [u8]) -> Result<&'record [u8]> {
        match shape {
            Shape::Leaf(read) => read(bytes),
            Shape::Array(item) => self.array(*item, bytes),
            Shape::Map(value) => self.map(*value, bytes),
            Shape::Nilable(_) if msgp::is_nil(bytes) => msgp::read_nil_bytes(bytes),
            Shape::Nilable(value) => self.value(*value, bytes),
            Shape::Record(fields) => self.record(fields, bytes),
        }
    }

    fn array<'record>(&self, item: Shape, bytes: &'record [u8]) -> Result<&'record [u8]> {
        let (count, mut rest) = msgp::read_array_header_bytes(bytes)?;
        for _ in 0..count {
            rest = self.value(item, rest)?;
        }
        Ok(rest)
    }

    fn map<'record>(&self, value: Shape, bytes: &'record [u8]) -> Result<&'record [u8]> {
        let (count, mut rest) = msgp::read_map_header_bytes(bytes)?;
        for _ in 0..count {
            rest = self.value(value, text(rest)?)?;
        }
        Ok(rest)
    }

    fn record<'record>(&self, fields: &'static [Field], bytes: &'record [u8]) -> Result<&'record [u8]> {
        let (count, mut rest) = msgp::read_map_header_bytes(bytes)?;
        for _ in 0..count {
            let (key, value) = msgp::read_map_key_zc(rest)?;
            let found = fields.iter().find(|field| self.name_of(field).as_bytes() == key);
            rest = match found {
                Some(field) => self.field(field, value)?,
                None => msgp::skip(value)?,
            };
        }
        Ok(rest)
    }

    fn name_of<'check>(&'check self, field: &Field) -> &'check str {
        if field.name == SECTION {
            self.section
        } else {
            field.name
        }
    }

    fn field<'record>(&self, field: &Field, bytes: &'record [u8]) -> Result<&'record [u8]> {
        self.value(field.shape, bytes).map_err(|error| {
            if field.name == SECTION {
                return msgp::wrap_error(error, &[self.section]);
            }
            let contexts = field.context.iter();
            contexts.fold(error, |error, context| msgp::wrap_error(error, &[context]))
        })
    }
}

/// Refuses a body the server's decoder refuses, with its error.
pub(crate) fn check(record: &[u8], section: &str) -> Result<()> {
    Check { section }.value(VERSION, record).map(|_| ())
}
