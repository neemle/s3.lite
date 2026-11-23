/// bitReader over the bytes of one block.
pub(super) struct BitReader<'a> {
    pub(super) data: &'a [u8],
    pub(super) pos: usize,
    pub(super) n: u64,
    pub(super) bits: u32,
}

impl<'a> BitReader<'a> {
pub(super) fn new(data: &'a [u8]) -> BitReader<'a> {
        BitReader {
            data,
            pos: 0,
            n: 0,
            bits: 0,
        }
    }

fn next_byte(&mut self) -> Option<u8> {
        let byte = self.data.get(self.pos).copied();
        self.pos += usize::from(byte.is_some());
        byte
    }

// ReadBits64: 0 when the data is used up
    pub(super) fn read_bits64(&mut self, bits: u32) -> u64 {
        while bits > self.bits {
            let Some(byte) = self.next_byte() else { return 0 };
            self.n = (self.n << 8) | byte as u64;
            self.bits += 8;
        }
        let value = (self.n >> (self.bits - bits)) & ((1u64 << bits) - 1);
        self.bits -= bits;
        value
    }

pub(super) fn read_bits(&mut self, bits: u32) -> usize {
        self.read_bits64(bits) as usize
    }

pub(super) fn read_bit(&mut self) -> bool {
        self.read_bits(1) != 0
    }

// PrefetchBytes: stops at the end of the data
    pub(super) fn prefetch(&mut self, n: u32) {
        for _ in 0..n {
            let Some(byte) = self.next_byte() else { return };
            self.n = (self.n << 8) | byte as u64;
            self.bits += 8;
        }
    }
}
