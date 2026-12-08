#![warn(unused_must_use)]


// os.O_RDONLY | 0x40000 // read with O_NOATIME
pub static READ_MODE: i32 = 0 | 0x40000;
