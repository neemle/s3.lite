//! The fields of a version body as the server's decoder knows them, in the order its encoder writes them: the type of
//! each, the error it is reported under, and when it is left out. Unknown fields and the bytes behind the map are ignored.
use anyhow::Result;
use s3lite_msgp as msgp;

/// The name of the record a version of the first form keeps for the vendor that wrote it.
pub(crate) const SECTION: &str = "";

/// Reads a single value and answers it as the server writes it.
pub(crate) type Reader = for<'record> fn(&'record [u8]) -> Result<(Vec<u8>, &'record [u8])>;

/// A single value comes with the bytes written for a field that has none.
#[derive(Clone, Copy)]
pub(crate) enum Shape {
    Leaf(Reader, &'static [u8]),
    Array(&'static Shape),
    Map(&'static Shape),
    Nilable(&'static Shape),
    Record(&'static [Field]),
}

/// When a field is left out of what is written; such a field also loses its value when a later read does not name it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Omit {
    Never,
    Absent,
    Empty,
}

pub(crate) struct Field {
    pub(crate) name: &'static str,
    pub(crate) shape: Shape,
    pub(crate) context: &'static [&'static str],
    pub(crate) omit: Omit,
}

macro_rules! field {
    ($name:expr, $shape:expr, $context:expr) => {
        field!($name, $shape, $context, Omit::Never)
    };
    ($name:expr, $shape:expr, $context:expr, $omit:expr) => {
        Field {
            name: $name,
            shape: $shape,
            context: $context,
            omit: $omit,
        }
    };
}

macro_rules! leaf {
    ($name:ident, $read:ident, $append:ident) => {
        fn $name(bytes: &[u8]) -> Result<(Vec<u8>, &[u8])> {
            let (value, rest) = msgp::$read(bytes)?;
            Ok((msgp::$append(Vec::new(), value), rest))
        }
    };
}

leaf!(int, read_int_bytes, append_int);
leaf!(int64, read_int64_bytes, append_int64);
leaf!(uint8, read_uint8_bytes, append_uint8);
leaf!(uint32, read_uint32_bytes, append_uint32);
leaf!(uint64, read_uint64_bytes, append_uint64);
leaf!(uint, read_uint_bytes, append_uint);
leaf!(boolean, read_bool_bytes, append_bool);
leaf!(time, read_wire_time_bytes, append_wire_time);

fn text(bytes: &[u8]) -> Result<(Vec<u8>, &[u8])> {
    let (value, rest) = msgp::read_map_key_zc(bytes)?;
    Ok((msgp::append_string_from_bytes(Vec::new(), value), rest))
}

fn blob(bytes: &[u8]) -> Result<(Vec<u8>, &[u8])> {
    let (value, rest) = msgp::read_bytes_zc(bytes)?;
    Ok((msgp::append_bytes(Vec::new(), value), rest))
}

fn id(bytes: &[u8]) -> Result<(Vec<u8>, &[u8])> {
    let mut value = [0; 16];
    let rest = msgp::read_exact_bytes(bytes, &mut value)?;
    Ok((msgp::append_bytes(Vec::new(), &value), rest))
}

const NO_ID: &[u8] = &[0xc4, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// The first instant of the year 1, the zero of the server's times.
pub(crate) const NO_TIME: &[u8] = &[0xc7, 12, 5, 0xff, 0xff, 0xff, 0xf1, 0x88, 0x6e, 0x09, 0, 0, 0, 0, 0];

const INT: Shape = Shape::Leaf(int, &[0]);
const INT64: Shape = Shape::Leaf(int64, &[0]);
const UINT8: Shape = Shape::Leaf(uint8, &[0]);
const UINT32: Shape = Shape::Leaf(uint32, &[0]);
const UINT64: Shape = Shape::Leaf(uint64, &[0]);
const UINT: Shape = Shape::Leaf(uint, &[0]);
const BOOL: Shape = Shape::Leaf(boolean, &[0xc2]);
const TEXT: Shape = Shape::Leaf(text, &[0xa0]);
const BLOB: Shape = Shape::Leaf(blob, &[0xc4, 0]);
const ID: Shape = Shape::Leaf(id, NO_ID);
const TIME: Shape = Shape::Leaf(time, NO_TIME);
const TEXTS: Shape = Shape::Array(&TEXT);
const INTS: Shape = Shape::Array(&INT64);
const TEXT_MAP: Shape = Shape::Map(&TEXT);
const BLOB_MAP: Shape = Shape::Map(&BLOB);

pub(crate) const OBJECT: &[Field] = &[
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
    field!("PartIdx", Shape::Array(&BLOB), &["PartIndices"], Omit::Absent),
    field!("Size", INT64, &["Size"]),
    field!("MTime", INT64, &["ModTime"]),
    field!("MetaSys", Shape::Nilable(&BLOB_MAP), &["MetaSys"]),
    field!("MetaUsr", Shape::Nilable(&TEXT_MAP), &["MetaUser"]),
];

pub(crate) const MARKER: &[Field] = &[
    field!("ID", ID, &["VersionID"]),
    field!("MTime", INT64, &["ModTime"]),
    field!("MetaSys", BLOB_MAP, &["MetaSys"], Omit::Absent),
];

pub(crate) const STAT: &[Field] = &[
    field!("Size", INT64, &["Size"]),
    field!("ModTime", TIME, &["ModTime"]),
    field!("Name", TEXT, &["Name"]),
    field!("Dir", BOOL, &["Dir"]),
    field!("Mode", UINT32, &["Mode"]),
];

const CHECKSUM: &[Field] = &[
    field!("PartNumber", INT, &["PartNumber"]),
    field!("Algorithm", UINT, &["Algorithm"]),
    field!("Hash", BLOB, &["Hash"]),
];

pub(crate) const ERASURE: &[Field] = &[
    field!("Algorithm", TEXT, &["Algorithm"]),
    field!("DataBlocks", INT, &["DataBlocks"]),
    field!("ParityBlocks", INT, &["ParityBlocks"]),
    field!("BlockSize", INT64, &["BlockSize"]),
    field!("Index", INT, &["Index"]),
    field!("Distribution", Shape::Array(&INT), &["Distribution"]),
    field!("Checksums", Shape::Array(&Shape::Record(CHECKSUM)), &["Checksums"]),
];

const PART: &[Field] = &[
    field!("e", TEXT, &["ETag"]),
    field!("n", INT, &["Number"]),
    field!("s", INT64, &["Size"]),
    field!("as", INT64, &["ActualSize"]),
    field!("mt", TIME, &["ModTime"]),
    field!("i", BLOB, &["Index"], Omit::Empty),
    field!("crc", TEXT_MAP, &["Checksums"], Omit::Absent),
    field!("err", TEXT, &["Error"], Omit::Empty),
];

const RELEASE: &[Field] = &[field!("Release", TEXT, &["Release"])];

pub(crate) const FIRST_FORM: &[Field] = &[
    field!("Version", TEXT, &["Version"]),
    field!("Format", TEXT, &["Format"]),
    field!("Stat", Shape::Record(STAT), &["Stat"]),
    field!("Erasure", Shape::Record(ERASURE), &["Erasure"]),
    field!(SECTION, Shape::Record(RELEASE), &[]),
    field!("Meta", TEXT_MAP, &["Meta"]),
    field!("Parts", Shape::Array(&Shape::Record(PART)), &["Parts"]),
    field!("VersionID", TEXT, &["VersionID"]),
    field!("DataDir", TEXT, &["DataDir"]),
];

pub(crate) const VERSION: &[Field] = &[
    field!("Type", UINT8, &["VersionType", "Type"]),
    field!(
        "V1Obj",
        Shape::Nilable(&Shape::Record(FIRST_FORM)),
        &["ObjectV1"],
        Omit::Absent
    ),
    field!(
        "V2Obj",
        Shape::Nilable(&Shape::Record(OBJECT)),
        &["ObjectV2"],
        Omit::Absent
    ),
    field!(
        "DelObj",
        Shape::Nilable(&Shape::Record(MARKER)),
        &["DeleteMarker"],
        Omit::Absent
    ),
    field!("v", UINT64, &["WrittenByVersion"]),
];
