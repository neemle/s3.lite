//! github.com/cosnicolaou/pbzip2/internal/bzip2: the decoder of ONE bzip2 block (a fork of compress/bzip2 with a
//! prefetching bit reader). It is a line by line port so that damaged data ends in the same error text, or in the same
//! garbage, as in Go: a bit reader that runs out of data keeps answering zeros and nobody checks its error. DOS-83.

const FINAL_INVALID: u16 = 0xffff;

fn structural(text: &str) -> String {
    format!("bzip2 data invalid: {text}")
}

/// bitReader over the bytes of one block.
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    n: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> BitReader<'a> {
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
    fn read_bits64(&mut self, bits: u32) -> u64 {
        while bits > self.bits {
            let Some(byte) = self.next_byte() else { return 0 };
            self.n = (self.n << 8) | byte as u64;
            self.bits += 8;
        }
        let value = (self.n >> (self.bits - bits)) & ((1u64 << bits) - 1);
        self.bits -= bits;
        value
    }

    fn read_bits(&mut self, bits: u32) -> usize {
        self.read_bits64(bits) as usize
    }

    fn read_bit(&mut self) -> bool {
        self.read_bits(1) != 0
    }

    // PrefetchBytes: stops at the end of the data
    fn prefetch(&mut self, n: u32) {
        for _ in 0..n {
            let Some(byte) = self.next_byte() else { return };
            self.n = (self.n << 8) | byte as u64;
            self.bits += 8;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Node {
    left: u16,
    right: u16,
    left_value: u16,
    right_value: u16,
}

impl Node {
    // the child and the leaf value on the side of `bit` (1 = left)
    fn pick(&self, bit: bool) -> (u16, u16) {
        if bit {
            (self.left, self.left_value)
        } else {
            (self.right, self.right_value)
        }
    }
}

struct Tree {
    nodes: Vec<Node>,
    next_node: usize,
    // codeLen - 1 in the low 3 bits, 0x8 = symbol, the value (symbol or node index) from bit 4
    shortcut: [u16; 256],
}

#[derive(Clone, Copy, Default)]
struct Code {
    code: u32,
    value: u16,
}

impl Tree {
    fn decode(&self, br: &mut BitReader) -> u16 {
        if br.bits < 8 {
            br.prefetch(7);
        }
        let mut node_index = 0u16;
        if br.bits >= 8 {
            let peek = ((br.n >> ((br.bits - 8) & 63)) & 0xff) as usize;
            let se = self.shortcut[peek];
            if se & 0x8 != 0 {
                br.bits -= (se & 0x7) as u32 + 1;
                return se >> 4;
            }
            br.bits -= 8;
            node_index = se >> 4;
        }
        loop {
            let node = self.nodes[node_index as usize];
            let bit = if br.bits > 0 {
                br.bits -= 1;
                ((br.n >> (br.bits & 63)) & 1) as u16
            } else {
                br.read_bits(1) as u16
            };
            let (next, leaf) = node.pick(bit == 1);
            node_index = next;
            if node_index == FINAL_INVALID {
                return leaf;
            }
        }
    }

    // the shortcut of a byte: the symbol its first bits decode to, or the node they lead to
    fn shortcut_entry(&self, index: usize) -> u16 {
        let (mut n, mut bi) = (0u16, index);
        for i in 0..8u16 {
            let (next, value) = self.nodes[n as usize].pick(bi & 128 != 0);
            if next == FINAL_INVALID {
                return (value << 4) | 0x8 | i;
            }
            (n, bi) = (next, bi << 1);
        }
        n << 4
    }

    fn build_shortcut(&mut self) {
        for index in 0..256usize {
            self.shortcut[index] = self.shortcut_entry(index);
        }
    }

    fn build_node(&mut self, codes: &[Code], level: u32) -> Result<u16, String> {
        let first_right = codes
            .iter()
            .position(|entry| entry.code & (1u32 << (31 - level)) != 0)
            .unwrap_or(codes.len());
        let (left, right) = codes.split_at(first_right);
        if left.is_empty() || right.is_empty() {
            if codes.len() < 2 {
                return Err(structural("empty Huffman tree"));
            }
            if level == 31 {
                return Err(structural("equal symbols in Huffman tree"));
            }
            return self.build_node(if left.is_empty() { right } else { left }, level + 1);
        }
        let node_index = self.next_node;
        self.next_node += 1;
        let (left_node, left_value) = self.child(left, level + 1)?;
        let (right_node, right_value) = self.child(right, level + 1)?;
        self.nodes[node_index] = Node {
            left: left_node,
            right: right_node,
            left_value,
            right_value,
        };
        Ok(node_index as u16)
    }

    // a leaf (its value) or a subtree (its node)
    fn child(&mut self, codes: &[Code], level: u32) -> Result<(u16, u16), String> {
        match codes {
            [one] => Ok((FINAL_INVALID, one.value)),
            _ => Ok((self.build_node(codes, level)?, 0)),
        }
    }
}

// newHuffmanTree
fn new_huffman_tree(lengths: &[u8]) -> Result<Tree, String> {
    let mut pairs: Vec<(u8, u16)> = lengths.iter().enumerate().map(|(i, &length)| (length, i as u16)).collect();
    pairs.sort();
    let (mut code, mut length) = (0u32, 32u8);
    let mut codes = vec![Code::default(); lengths.len()];
    for i in (0..pairs.len()).rev() {
        length = length.min(pairs[i].0);
        codes[i] = Code {
            code,
            value: pairs[i].1,
        };
        code = code.wrapping_add(1u32.wrapping_shl(32 - length as u32));
    }
    codes.sort_by_key(|entry| entry.code);
    let mut tree = Tree {
        nodes: vec![Node::default(); codes.len()],
        next_node: 0,
        shortcut: [0; 256],
    };
    let root = tree.build_node(&codes, 0);
    tree.build_shortcut();
    root.map(|_| tree)
}

/// moveToFrontDecoder
struct Mtf(Vec<u8>);

impl Mtf {
    fn decode(&mut self, n: usize) -> u8 {
        let value = self.0[n];
        self.0.copy_within(0..n, 1);
        self.0[0] = value;
        value
    }
}

/// crc: the bzip2 block CRC, kept in its finished form like the Go code.
#[derive(Default)]
struct Crc {
    val: u32,
}

// the table entry of a byte (polynomial 0x04c11db7, most significant bit first)
fn crc_entry(i: u32) -> u32 {
    (0..8).fold(i << 24, |crc, _| {
        if crc & 0x8000_0000 != 0 {
            (crc << 1) ^ 0x04c1_1db7
        } else {
            crc << 1
        }
    })
}

fn crc_table() -> &'static [u32; 256] {
    static T: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut table = [0u32; 256];
        table.iter_mut().enumerate().for_each(|(i, entry)| *entry = crc_entry(i as u32));
        table
    })
}

impl Crc {
    fn update(&mut self, buffer: &[u8]) {
        let table = crc_table();
        let mut crc = !self.val;
        for &byte in buffer {
            crc = (crc << 8) ^ table[((crc >> 24) as u8 ^ byte) as usize];
        }
        self.val = !crc;
    }
}

// the entropy decoded block before the inverse BWT
struct Block {
    tt: Vec<u32>,
    counts: [usize; 256],
    orig_ptr: usize,
    want_crc: u32,
}

// the symbol bitmap and the selectors
fn read_symbols(br: &mut BitReader) -> Result<Vec<u8>, String> {
    let range_used = br.read_bits(16);
    let mut symbols = Vec::new();
    for sym_range in 0..16usize {
        if range_used & (1 << (15 - sym_range)) != 0 {
            let bits = br.read_bits(16);
            (0..16usize)
                .filter(|symbol| bits & (1 << (15 - symbol)) != 0)
                .for_each(|symbol| symbols.push((16 * sym_range + symbol) as u8));
        }
    }
    if symbols.is_empty() {
        return Err(structural("no symbols in input"));
    }
    Ok(symbols)
}

fn read_selectors(br: &mut BitReader, num_trees: usize) -> Result<Vec<u8>, String> {
    let num_selectors = br.read_bits(15);
    let mut mtf = Mtf((0..num_trees as u8).collect());
    let mut index = Vec::with_capacity(num_selectors);
    for _ in 0..num_selectors {
        let mut count = 0;
        while br.read_bit() {
            count += 1;
        }
        if count >= num_trees {
            return Err(structural("tree index too large"));
        }
        index.push(mtf.decode(count));
    }
    Ok(index)
}

fn read_trees(br: &mut BitReader, num_trees: usize, alphabet: usize) -> Result<Vec<Tree>, String> {
    let mut trees = Vec::with_capacity(num_trees);
    let mut lengths = vec![0u8; alphabet];
    for _ in 0..num_trees {
        // the code lengths are delta encoded from a 5 bit base value
        let mut length = br.read_bits(5) as i64;
        for slot in lengths.iter_mut() {
            *slot = next_length(br, &mut length)?;
        }
        trees.push(new_huffman_tree(&lengths)?);
    }
    Ok(trees)
}

// the next code length: a 0 bit ends it, each pair of bits 1x moves the length by one
fn next_length(br: &mut BitReader, length: &mut i64) -> Result<u8, String> {
    loop {
        if !(1..=20).contains(length) {
            return Err(structural("Huffman length out of range"));
        }
        if !br.read_bit() {
            return Ok(*length as u8);
        }
        *length += if br.read_bit() { -1 } else { 1 };
    }
}

// the Huffman / MTF / run length loop of readBlock
struct Entropy<'a> {
    trees: &'a [Tree],
    selectors: &'a [u8],
    num_symbols: usize,
    block_size: usize,
}

fn decode_symbols(br: &mut BitReader, entropy: &Entropy, mtf: &mut Mtf, blk: &mut Block) -> Result<usize, String> {
    let mut current = &entropy.trees[entropy.selectors[0] as usize];
    let (mut selector_index, mut decoded) = (1usize, 0usize);
    let (mut repeat, mut repeat_power, mut buf_index) = (0usize, 0usize, 0usize);
    loop {
        if decoded == 50 {
            current = next_tree(entropy, selector_index)?;
            selector_index += 1;
            decoded = 0;
        }
        let symbol = current.decode(br) as usize;
        decoded += 1;
        if symbol < 2 {
            add_run(&mut repeat, &mut repeat_power, symbol)?;
            continue;
        }
        buf_index = flush_run(entropy, mtf, blk, buf_index, std::mem::take(&mut repeat))?;
        if symbol == entropy.num_symbols - 1 {
            return Ok(buf_index);
        }
        let byte = mtf.decode(symbol - 1);
        if buf_index >= entropy.block_size {
            return Err(structural("data exceeds block size"));
        }
        blk.tt[buf_index] = byte as u32;
        blk.counts[byte as usize] += 1;
        buf_index += 1;
    }
}

// RUNA / RUNB: the bits of the run length
fn add_run(repeat: &mut usize, power: &mut usize, symbol: usize) -> Result<(), String> {
    if *repeat == 0 {
        *power = 1;
    }
    *repeat += *power << symbol;
    *power <<= 1;
    // the limit of 2 million comes from the bzip2 source
    if *repeat > 2 * 1024 * 1024 {
        return Err(structural("repeat count too large"));
    }
    Ok(())
}

// the tree of the next group of 50 symbols
fn next_tree<'a>(entropy: &Entropy<'a>, selector_index: usize) -> Result<&'a Tree, String> {
    let Some(&sel) = entropy.selectors.get(selector_index) else {
        return Err(structural("insufficient selector indices for number of symbols"));
    };
    entropy.trees
        .get(sel as usize)
        .ok_or_else(|| structural("tree selector out of range"))
}

// a complete run length: the last output symbol is replicated
fn flush_run(entropy: &Entropy, mtf: &Mtf, blk: &mut Block, buf_index: usize, repeat: usize) -> Result<usize, String> {
    if repeat == 0 {
        return Ok(buf_index);
    }
    if repeat > entropy.block_size - buf_index {
        return Err(structural("repeats past end of block"));
    }
    let byte = mtf.0[0];
    blk.counts[byte as usize] += repeat;
    blk.tt[buf_index..buf_index + repeat]
        .iter_mut()
        .for_each(|entry| *entry = byte as u32);
    Ok(buf_index + repeat)
}

// the start of a block: the CRC, the origin pointer and the symbols in use
fn read_block_start(br: &mut BitReader) -> Result<(u32, usize, Vec<u8>), String> {
    let want_crc = br.read_bits64(32) as u32;
    if br.read_bits(1) != 0 {
        return Err(structural("deprecated randomized files"));
    }
    let orig_ptr = br.read_bits(24);
    Ok((want_crc, orig_ptr, read_symbols(br)?))
}

// readBlock: the block after its magic; the entropy decoded values in `tt` and their count
fn read_block(br: &mut BitReader, block_size: usize) -> Result<(Block, usize), String> {
    let (want_crc, orig_ptr, symbols) = read_block_start(br)?;
    let num_trees = br.read_bits(3);
    if !(2..=6).contains(&num_trees) {
        return Err(structural("invalid number of Huffman trees"));
    }
    let selectors = read_selectors(br, num_trees)?;
    let num_symbols = symbols.len() + 2;
    let trees = read_trees(br, num_trees, num_symbols)?;
    match selectors.first() {
        None => return Err(structural("no tree selectors given")),
        Some(&selector) if selector as usize >= trees.len() => return Err(structural("tree selector out of range")),
        _ => {}
    }
    let mut blk = Block {
        tt: vec![0u32; block_size],
        counts: [0; 256],
        orig_ptr,
        want_crc,
    };
    let entropy = Entropy {
        trees: &trees,
        selectors: &selectors,
        num_symbols,
        block_size,
    };
    let n = decode_symbols(br, &entropy, &mut Mtf(symbols), &mut blk)?;
    if orig_ptr >= n {
        return Err(structural("origPtr out of bounds"));
    }
    Ok((blk, n))
}

// inverseBWT: the index of the first byte
fn inverse_bwt(tt: &mut [u32], orig_ptr: usize, counts: &mut [usize; 256]) -> u32 {
    let mut sum = 0;
    for count in counts.iter_mut() {
        sum += *count;
        *count = sum - *count;
    }
    for i in 0..tt.len() {
        let byte = (tt[i] & 0xff) as usize;
        tt[counts[byte]] |= (i as u32) << 8;
        counts[byte] += 1;
    }
    tt[orig_ptr] >> 8
}

// readFromBlock to the end: the run length decoding of the bytes in tt
fn run_length_decode(tt: &[u32], mut t_pos: u32) -> Vec<u8> {
    let (mut out, mut byte_repeats, mut last): (Vec<u8>, u32, i32) = (Vec::new(), 0, -1);
    for _ in 0..tt.len() {
        let value = tt[t_pos as usize];
        let byte = value as u8;
        t_pos = value >> 8;
        if byte_repeats == 3 {
            byte_repeats = 0;
            if byte > 0 {
                out.extend(std::iter::repeat_n(last as u8, byte as usize));
                last = -1;
            }
            continue;
        }
        if last == byte as i32 {
            byte_repeats += 1;
        } else {
            last = byte as i32;
            byte_repeats = 0;
        }
        out.push(byte);
    }
    out
}

/// A decoded block: its bytes (also when the block is bad: whatever ReadAll returned) and the error.
pub struct Decoded {
    pub data: Vec<u8>,
    pub err: Option<String>,
}

/// NewBlockReader(blockSize, src, start) read to the end (io.ReadAll).
pub(crate) fn decompress_block(block_size: usize, source: &[u8], start: u32) -> Decoded {
    if source.is_empty() {
        return Decoded {
            data: Vec::new(),
            err: None,
        };
    }
    let mut br = BitReader::new(source);
    br.read_bits64(start);
    let (mut blk, n) = match read_block(&mut br, block_size) {
        Ok(x) => x,
        Err(error) => {
            return Decoded {
                data: Vec::new(),
                err: Some(error),
            }
        }
    };
    let t_pos = inverse_bwt(&mut blk.tt[..n], blk.orig_ptr, &mut blk.counts);
    let data = run_length_decode(&blk.tt[..n], t_pos);
    let mut crc = Crc::default();
    crc.update(&data);
    let error = (crc.val != blk.want_crc).then(|| "block checksum mismatch".to_string());
    Decoded { data, err: error }
}
