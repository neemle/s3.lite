mod from_dare;
mod encrypt_decrypt;
mod dst_buffer;
mod algorithm;
mod constants;
mod stream;
mod stream_reader;

pub use from_dare::FromDare;
pub use encrypt_decrypt::{decrypt, decrypt_buffer, decrypt_reader, decrypt_writer, encrypt, encrypt_reader};
pub(super) use encrypt_decrypt::copy_through;
pub use dst_buffer::DstBuffer;
pub use algorithm::Algorithm;
pub use constants::{AES_256_GCM, CHA_CHA20_POLY1305, DEFAULT_BUF_SIZE};
pub use stream::Stream;
pub use stream_reader::StreamReader;

use encrypt_decrypt::{stream_header};
