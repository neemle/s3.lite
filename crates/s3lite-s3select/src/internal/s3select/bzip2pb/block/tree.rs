use crate::internal::s3select::bzip2pb::block::constants::FINAL_INVALID;
use crate::internal::s3select::bzip2pb::block::tree_read::structural;
use crate::internal::s3select::bzip2pb::block::bit_reader::BitReader;
use crate::internal::s3select::bzip2pb::block::node::Node;
use crate::internal::s3select::bzip2pb::block::code::Code;

pub(super) struct Tree {
    pub(super) nodes: Vec<Node>,
    pub(super) next_node: usize,
    // codeLen - 1 in the low 3 bits, 0x8 = symbol, the value (symbol or node index) from bit 4
    pub(super) shortcut: [u16; 256],
}

impl Tree {
pub(super) fn decode(&self, br: &mut BitReader) -> u16 {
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

pub(super) fn build_shortcut(&mut self) {
        for index in 0..256usize {
            self.shortcut[index] = self.shortcut_entry(index);
        }
    }

pub(super) fn build_node(&mut self, codes: &[Code], level: u32) -> Result<u16, String> {
        let first_right = codes
            .iter()
            .position(|entry| entry.code & (1u32 << (31 - level)) != 0)
            .unwrap_or(codes.len());
        let (left, right) = codes.split_at(first_right);
        if left.is_empty() || right.is_empty() {
            // (a code of more than one symbol: the alphabet has at least 3)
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
