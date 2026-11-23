use crate::internal::s3select::bzip2pb::block::bit_reader::BitReader;
use crate::internal::s3select::bzip2pb::block::node::Node;
use crate::internal::s3select::bzip2pb::block::tree::Tree;
use crate::internal::s3select::bzip2pb::block::code::Code;
use crate::internal::s3select::bzip2pb::block::mtf::Mtf;
use crate::internal::s3select::bzip2pb::block::block::Block;
use crate::internal::s3select::bzip2pb::block::entropy::Entropy;

pub(super) fn structural(text: &str) -> String {
    format!("bzip2 data invalid: {text}")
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

pub(super) fn crc_table() -> &'static [u32; 256] {
    static T: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut table = [0u32; 256];
        table.iter_mut().enumerate().for_each(|(i, entry)| *entry = crc_entry(i as u32));
        table
    })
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
    // (a selector is less than the number of the trees: read_selectors checked it)
    Ok(&entropy.trees[sel as usize])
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
pub(super) fn read_block(br: &mut BitReader, block_size: usize) -> Result<(Block, usize), String> {
    let (want_crc, orig_ptr, symbols) = read_block_start(br)?;
    let num_trees = br.read_bits(3);
    if !(2..=6).contains(&num_trees) {
        return Err(structural("invalid number of Huffman trees"));
    }
    let selectors = read_selectors(br, num_trees)?;
    let num_symbols = symbols.len() + 2;
    let trees = read_trees(br, num_trees, num_symbols)?;
    if selectors.is_empty() {
        return Err(structural("no tree selectors given"));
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
pub(super) fn inverse_bwt(tt: &mut [u32], orig_ptr: usize, counts: &mut [usize; 256]) -> u32 {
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
