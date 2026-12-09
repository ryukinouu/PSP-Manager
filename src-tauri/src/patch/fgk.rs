//! Unpacks the sections of an xdelta patch made with `xdelta3 -S fgk`: a Huffman code that
//! is not written into the patch but built up from the bytes themselves as they are decoded
//! (Faller, Gallager and Knuth's method). The code goes on from one section to the next of
//! its kind, so a decoder lives as long as the patch is read.
//!
//! This follows xdelta3's decoder (xdelta3-fgk.h, Copyright Joshua P. MacDonald, Apache
//! License 2.0: see THIRD-PARTY-NOTICES.md) step by step, rewritten in Rust: the tree
//! has to change exactly as the one that packed the bytes did, down to which of two equal
//! nodes is moved. The original works with pointers; here every pointer is the number of a
//! node, and "no node" is the number of one spare node at the end, so that a mistake cannot
//! reach outside the tree.

const ALPHABET: usize = 256;
/// A tree of 256 leaves has at most 255 nodes above them.
const NODES: usize = 2 * ALPHABET - 1;
const BLOCKS: usize = 2 * NODES;
/// No node, and no block.
const NIL: usize = NODES;
const NO_BLOCK: usize = BLOCKS;

/// What was wrong, for `Error::Damaged`.
type Bad = &'static str;
const BROKEN: Bad = "a packed section does not follow its own code";

/// A node of the tree. `weight` counts how often its byte (a leaf) or the bytes below it have
/// been seen. `left` and `right` are its neighbours in the list of all nodes by weight. A
/// byte that has not been seen yet is in no tree: such "zeros" form a list of their own
/// through `left_child` and `right_child`, and one leaf of the tree stands for all of them.
#[derive(Clone, Copy)]
struct Node {
    weight: u32,
    parent: usize,
    left_child: usize,
    right_child: usize,
    left: usize,
    right: usize,
    /// The nodes of one weight are a block; this is the block's number.
    block: usize,
}

pub struct Fgk {
    nodes: Vec<Node>,
    /// For a block in use: its leader, the node of that weight nearest to the heavier ones.
    /// For a free block: the next free one.
    blocks: Vec<usize>,
    free_block: usize,
    /// How many bytes have not been seen yet: 2^`zero_exp` + `zero_rem`.
    zeros: usize,
    zero_exp: usize,
    zero_rem: usize,
    /// The bits that say which unseen byte comes, as far as they are read.
    coded: [u8; 16],
    depth: usize,
    /// Where in the tree the bits read so far have led.
    at: usize,
    first_zero: usize,
    root: usize,
    free_node: usize,
}

impl Default for Fgk {
    fn default() -> Fgk {
        Fgk::new()
    }
}

impl Fgk {
    pub fn new() -> Fgk {
        let unset = Node { weight: 0, parent: NIL, left_child: NIL, right_child: NIL, left: NIL, right: NIL, block: NO_BLOCK };
        let mut nodes = vec![unset; NODES + 1];
        // Every byte starts as a zero, in a list in the order of their values.
        for (i, node) in nodes.iter_mut().enumerate().take(ALPHABET) {
            node.right_child = if i < ALPHABET - 1 { i + 1 } else { NIL };
            node.left_child = if i >= 1 { i - 1 } else { NIL };
        }
        let mut blocks: Vec<usize> = (1..=BLOCKS + 1).collect();
        blocks[BLOCKS - 1] = NO_BLOCK;
        blocks[BLOCKS] = NO_BLOCK;
        let mut fgk = Fgk { nodes, blocks, free_block: 0, zeros: ALPHABET + 2, zero_exp: 0, zero_rem: 0, coded: [0; 16], depth: 0, at: 0, first_zero: 0, root: 0, free_node: ALPHABET };
        // Twice: once to count down to the alphabet's size, once to split that count.
        fgk.count_zeros_down();
        fgk.count_zeros_down();
        fgk
    }

    /// One zero less: splits the new count into a power of two and the rest.
    fn count_zeros_down(&mut self) {
        self.zeros = self.zeros.saturating_sub(1);
        self.zero_exp = 0;
        let mut i = self.zeros;
        while i > 1 {
            self.zero_exp += 1;
            i >>= 1;
        }
        self.zero_rem = self.zeros.saturating_sub(1 << self.zero_exp);
    }

    fn make_block(&mut self, leader: usize) -> Result<usize, Bad> {
        let block = self.free_block;
        if block >= BLOCKS {
            return Err(BROKEN);
        }
        self.free_block = self.blocks[block];
        self.blocks[block] = leader;
        Ok(block)
    }

    fn free(&mut self, block: usize) {
        self.blocks[block] = self.free_block;
        self.free_block = block;
    }

    /// Takes one bit; true when it completes the code of a byte.
    fn bit(&mut self, bit: bool) -> bool {
        if self.nodes[self.at].weight == 0 {
            // At the leaf of the zeros: the bits now count through the list of zeros.
            let wanted = if self.zero_rem == 0 { self.zero_exp } else { self.zero_exp + 1 };
            if self.depth < self.coded.len() {
                self.coded[self.depth] = bit as u8;
            }
            self.depth += 1;
            return self.depth >= wanted;
        }
        self.at = if bit { self.nodes[self.at].right_child } else { self.nodes[self.at].left_child };
        if self.nodes[self.at].left_child != NIL {
            return false;
        }
        // A leaf: a byte seen before, or the zeros (complete only if one zero is left).
        self.nodes[self.at].weight != 0 || self.zeros == 1
    }

    /// The byte whose code is complete; the tree learns of it.
    fn byte(&mut self) -> Result<u8, Bad> {
        let mut byte = self.at;
        if self.nodes[self.at].weight == 0 {
            let mut n = 0usize;
            for bit in &self.coded[..self.depth.clamp(1, self.coded.len())] {
                n = (n << 1) | *bit as usize;
            }
            byte = self.nth_zero(n);
        }
        self.depth = 0;
        if byte >= ALPHABET {
            return Err(BROKEN);
        }
        self.update(byte)?;
        self.at = self.root;
        Ok(byte as u8)
    }

    fn nth_zero(&self, mut n: usize) -> usize {
        let mut zero = self.first_zero;
        while n != 0 && self.nodes[zero].right_child != NIL {
            zero = self.nodes[zero].right_child;
            n -= 1;
        }
        zero
    }

    /// Counts one more of `byte`: its leaf and every node above it gain a weight of one, and
    /// are moved so that the nodes stay in the order of their weights.
    fn update(&mut self, byte: usize) -> Result<(), Bad> {
        let mut node = if self.nodes[byte].weight == 0 { self.leave_the_zeros(byte)? } else { byte };
        let mut steps = 0;
        while node != self.root {
            self.move_right(node);
            self.promote(node)?;
            self.nodes[node].weight += 1;
            node = self.nodes[node].parent;
            steps += 1;
            if node == NIL || steps > NODES {
                return Err(BROKEN);
            }
        }
        self.nodes[self.root].weight += 1;
        Ok(())
    }

    /// Swaps `forward` with the leader of its block, so that it is the last of its weight and
    /// can become heavier.
    fn move_right(&mut self, forward: usize) {
        let back = self.blocks[self.nodes[forward].block];
        if forward == back || self.nodes[forward].parent == back || self.nodes[forward].weight == 0 {
            return;
        }
        let n = &mut self.nodes;
        // Their places in the list by weight.
        let back_right = n[back].right;
        n[back_right].left = forward;
        let forward_left = n[forward].left;
        if forward_left != NIL {
            n[forward_left].right = back;
        }
        let was = n[forward].right;
        n[forward].right = n[back].right;
        if was == back {
            n[back].right = forward;
        } else {
            n[was].left = back;
            n[back].right = was;
        }
        let was = n[back].left;
        n[back].left = n[forward].left;
        if was == forward {
            n[forward].left = back;
        } else {
            n[was].right = forward;
            n[forward].left = was;
        }
        // Their places in the tree.
        let (forward_parent, back_parent) = (n[forward].parent, n[back].parent);
        let forward_is_right = n[forward_parent].right_child == forward;
        let back_is_right = n[back_parent].right_child == back;
        n[forward].parent = back_parent;
        n[back].parent = forward_parent;
        if forward_is_right {
            n[forward_parent].right_child = back;
        } else {
            n[forward_parent].left_child = back;
        }
        if back_is_right {
            n[back_parent].right_child = forward;
        } else {
            n[back_parent].left_child = forward;
        }
        let block = n[forward].block;
        self.blocks[block] = forward;
    }

    /// Moves `node`, the leader of its block, into the block of the next weight.
    fn promote(&mut self, node: usize) -> Result<(), Bad> {
        let (right, left, block) = (self.nodes[node].right, self.nodes[node].left, self.nodes[node].block);
        if self.nodes[node].weight == 0 {
            return Ok(());
        }
        // The node above the zeros: it is as heavy as its other child, which was counted
        // already, and the two change blocks together.
        let left_child = self.nodes[node].left_child;
        if left == self.nodes[node].right_child && left_child != NIL && self.nodes[left_child].weight == 0 {
            if self.nodes[node].weight == self.nodes[right].weight.wrapping_sub(1) && right != self.root {
                self.free(block);
                self.nodes[node].block = self.nodes[right].block;
                self.nodes[left].block = self.nodes[right].block;
            }
            return Ok(());
        }
        if left == self.first_zero {
            return Ok(());
        }
        // What stays behind in the block gets a new leader, or the block is given up.
        if self.nodes[left].block == block {
            self.blocks[block] = left;
        } else {
            self.free(block);
        }
        self.nodes[node].block = if self.nodes[node].weight == self.nodes[right].weight.wrapping_sub(1) && right != self.root {
            self.nodes[right].block
        } else {
            self.make_block(node)?
        };
        Ok(())
    }

    /// A byte is seen for the first time: it leaves the list of zeros and becomes a leaf, on
    /// a new node that takes the place of the zeros' leaf and has that leaf as its other child.
    fn leave_the_zeros(&mut self, byte: usize) -> Result<usize, Bad> {
        if self.zeros == 1 {
            // The last one: the zeros' leaf simply becomes its leaf.
            self.nodes[byte].right_child = NIL;
            let right = self.nodes[byte].right;
            self.nodes[byte].block = if self.nodes[right].weight == 1 { self.nodes[right].block } else { self.make_block(byte)? };
            self.first_zero = NIL;
            return Ok(byte);
        }
        let zero = self.first_zero;
        let inner = self.free_node;
        if inner >= NODES {
            return Err(BROKEN);
        }
        self.free_node += 1;
        self.nodes[inner].parent = self.nodes[zero].parent;
        self.nodes[inner].right = self.nodes[zero].right;
        self.nodes[inner].weight = 0;
        self.nodes[inner].right_child = byte;
        self.nodes[inner].left = byte;
        if self.first_zero == self.root {
            // The first byte of all.
            self.root = inner;
            self.nodes[byte].block = self.make_block(byte)?;
            self.nodes[inner].block = self.make_block(inner)?;
        } else {
            let right = self.nodes[inner].right;
            self.nodes[right].left = inner;
            let parent = self.nodes[zero].parent;
            if self.nodes[parent].right_child == zero {
                self.nodes[parent].right_child = inner;
            } else {
                self.nodes[parent].left_child = inner;
            }
            self.nodes[inner].block = if self.nodes[right].weight == 1 { self.nodes[right].block } else { self.make_block(inner)? };
            self.nodes[byte].block = self.nodes[inner].block;
        }
        self.unlist_zero(byte);
        self.nodes[inner].left_child = self.first_zero;
        self.nodes[byte].right = inner;
        self.nodes[byte].left = self.first_zero;
        self.nodes[byte].parent = inner;
        self.nodes[byte].left_child = NIL;
        self.nodes[byte].right_child = NIL;
        let first = self.first_zero;
        self.nodes[first].parent = inner;
        self.nodes[first].right = byte;
        Ok(byte)
    }

    /// Takes a byte out of the list of zeros.
    fn unlist_zero(&mut self, byte: usize) {
        if self.zeros == 1 {
            return;
        }
        self.count_zeros_down();
        let (before, after) = (self.nodes[byte].left_child, self.nodes[byte].right_child);
        if before == NIL {
            self.first_zero = self.nodes[self.first_zero].right_child;
            let first = self.first_zero;
            self.nodes[first].left_child = NIL;
        } else if after == NIL {
            self.nodes[before].right_child = NIL;
        } else {
            self.nodes[after].left_child = before;
            self.nodes[before].right_child = after;
        }
    }

    /// Unpacks a section into `size` bytes; also says how many bytes of `packed` it took.
    pub fn unpack(&mut self, packed: &[u8], size: usize) -> Result<(Vec<u8>, usize), Bad> {
        let mut out = Vec::with_capacity(size);
        if size == 0 {
            return Err("a packed section is empty");
        }
        for (taken, byte) in packed.iter().enumerate() {
            // Within a byte the lowest bit comes first. Bits left over in the last byte of a
            // section are not used.
            for shift in 0..8 {
                if self.bit(byte >> shift & 1 != 0) {
                    out.push(self.byte()?);
                    if out.len() == size {
                        return Ok((out, taken + 1));
                    }
                }
                if self.at == NIL {
                    return Err(BROKEN);
                }
            }
        }
        Err("a packed section ends too early")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The packer, as plainly as it can be written: the code of a byte is the way from the
    /// root to its leaf; for a byte not seen before, the way to the zeros' leaf and then its
    /// place in the list of zeros. Only for these tests: it walks the decoder's own tree.
    fn pack(text: &[u8]) -> Vec<u8> {
        pack_on(&mut Fgk::new(), text)
    }

    /// One more section from a packer that has packed others before.
    fn pack_on(fgk: &mut Fgk, text: &[u8]) -> Vec<u8> {
        let mut bits = Vec::new();
        for byte in text {
            let byte = *byte as usize;
            let seen = fgk.nodes[byte].weight != 0;
            let leaf = if seen { byte } else { fgk.first_zero };
            let mut way = Vec::new();
            let mut node = leaf;
            while node != fgk.root {
                let parent = fgk.nodes[node].parent;
                way.push(fgk.nodes[parent].right_child == node);
                node = parent;
            }
            way.reverse();
            bits.extend(way);
            if !seen && fgk.zeros > 1 {
                let mut place = 0;
                let mut zero = fgk.first_zero;
                while zero != byte {
                    zero = fgk.nodes[zero].right_child;
                    place += 1;
                }
                let wanted = if fgk.zero_rem == 0 { fgk.zero_exp } else { fgk.zero_exp + 1 };
                bits.extend((0..wanted).rev().map(|bit| place >> bit & 1 != 0));
            }
            fgk.update(byte).unwrap();
        }
        let mut packed = vec![0u8; bits.len().div_ceil(8)];
        for (i, bit) in bits.iter().enumerate() {
            packed[i / 8] |= (*bit as u8) << (i % 8);
        }
        packed
    }

    #[test]
    fn what_was_packed_comes_back() {
        // Real sections are unpacked in vcdiff.rs, from patches xdelta3 made; this checks the
        // tree against itself, with all 256 bytes seen and many of them often.
        let mut text: Vec<u8> = b"the quick brown fox jumps over the lazy dog, again and again and again".to_vec();
        text.extend(0..=255u8);
        text.extend((0..5000u32).map(|i| (i * i % 251) as u8));
        text.extend(0..=255u8);
        let packed = pack(&text);
        assert!(packed.len() < text.len());
        let (out, used) = Fgk::new().unpack(&packed, text.len()).unwrap();
        assert_eq!((out, used), (text, packed.len()));
    }

    #[test]
    fn the_code_goes_on_from_one_section_to_the_next() {
        let (first, second) = (b"hello hello hello".to_vec(), b"hello yellow fellow".to_vec());
        let mut packer = Fgk::new();
        let sections = [pack_on(&mut packer, &first), pack_on(&mut packer, &second)];
        let mut fgk = Fgk::new();
        assert_eq!(fgk.unpack(&sections[0], first.len()).unwrap(), (first, sections[0].len()));
        assert_eq!(fgk.unpack(&sections[1], second.len()).unwrap(), (second.clone(), sections[1].len()));
        // A tree that has not seen the first section reads the second one wrongly.
        assert_ne!(Fgk::new().unpack(&sections[1], second.len()).ok().map(|(out, _)| out), Some(second));
    }

    #[test]
    fn a_section_that_ends_early_is_an_error_and_nothing_crashes() {
        let packed = pack(b"abracadabra");
        assert!(Fgk::new().unpack(&packed[..packed.len() - 1], 11).is_err());
        assert!(Fgk::new().unpack(&packed, 0).is_err());
        assert!(Fgk::new().unpack(&[], 3).is_err());
        // Any bits at all decode to some bytes: the tree is always a whole tree.
        let mut state = 99u32;
        let mut fgk = Fgk::new();
        for round in 0..400 {
            let bytes: Vec<u8> = (0..200)
                .map(|_| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (state >> 16) as u8
                })
                .collect();
            let (out, used) = fgk.unpack(&bytes, 100 + round % 50).unwrap();
            assert!(out.len() == 100 + round % 50 && used <= bytes.len());
        }
    }
}
