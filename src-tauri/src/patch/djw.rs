//! Unpacks a section of an xdelta patch made with `xdelta3 -S djw`: a Huffman code with up to
//! eight tables, chosen per stretch of the section, much as bzip2 does it. Every section
//! stands alone: its tables come first, then the coded bytes.
//!
//! This follows xdelta3's decoder (xdelta3-djw.h, Copyright Joshua P. MacDonald, Apache License
//! 2.0: see THIRD-PARTY-NOTICES.md) step by step, rewritten in Rust, because
//! the format is defined by nothing but that code. What that code leaves to assertions is
//! checked here, so a damaged patch is an error and never a crash.

const ALPHABET: usize = 256;
/// The longest code for a byte, and how many symbols code a length: the lengths 1..=20 moved
/// to the front as they are used, and the two symbols that repeat the last one.
const MAX_CODE: usize = 20;
const LENGTH_CODES: usize = MAX_CODE + 2;
const RUN_1: usize = 1;
const MAX_GROUPS: usize = 8;
/// The longest code for a length, and for the choice of a table.
const MAX_LENGTH_CODE: usize = 15;
const MAX_CHOICE_CODE: usize = 7;
/// The lengths that are always coded, and those that are only if the section says so (in
/// this order): the order they start in before any is moved to the front.
const BASIC: [u8; 5] = [4, 5, 6, 7, 8];
const EXTRA: [u8; 15] = [9, 10, 3, 11, 2, 12, 13, 1, 14, 15, 16, 17, 18, 19, 20];

/// What was wrong, for `Error::Damaged`.
type Bad = &'static str;

/// The section's bits: within a byte the lowest bit comes first; a number is written with its
/// highest bit first.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
    byte: u8,
    mask: u16,
}

impl<'a> Bits<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Bits { bytes, at: 0, byte: 0, mask: 0x100 }
    }

    fn bit(&mut self) -> Result<bool, Bad> {
        if self.mask == 0x100 {
            self.byte = *self.bytes.get(self.at).ok_or("a packed section ends too early")?;
            self.at += 1;
            self.mask = 1;
        }
        let bit = self.byte as u16 & self.mask != 0;
        self.mask <<= 1;
        Ok(bit)
    }

    fn number(&mut self, bits: usize) -> Result<usize, Bad> {
        let mut value = 0;
        for _ in 0..bits {
            value = (value << 1) | self.bit()? as usize;
        }
        Ok(value)
    }
}

/// A Huffman code as its decoder: the symbols in the order of their codes, and for each code
/// length the first code of it and the last.
struct Code {
    inorder: Vec<usize>,
    base: [usize; LENGTH_CODES + 1],
    limit: [usize; LENGTH_CODES + 1],
    shortest: usize,
    longest: usize,
}

impl Code {
    /// The code in which symbol `i` has a code of `lengths[i]` bits (0: it has none).
    fn new(lengths: &[u8], longest_allowed: usize) -> Result<Code, Bad> {
        let mut count = [0usize; LENGTH_CODES + 1];
        for length in lengths {
            if *length as usize > longest_allowed {
                return Err("a code in a packed section is too long");
            }
            count[*length as usize] += 1;
        }
        let Some(shortest) = (1..=longest_allowed).find(|length| count[*length] > 0) else {
            // No symbol has a code. Nothing can be decoded with it; it is an error only if
            // something is (a table may go unused).
            return Ok(Code { inorder: Vec::new(), base: [0; LENGTH_CODES + 1], limit: [0; LENGTH_CODES + 1], shortest: 1, longest: 0 });
        };
        let longest = (1..=longest_allowed).rev().find(|length| count[*length] > 0).unwrap_or(shortest);
        let mut first = [0usize; LENGTH_CODES + 1];
        let mut base = [0usize; LENGTH_CODES + 1];
        let mut limit = [0usize; LENGTH_CODES + 1];
        limit[shortest] = count[shortest] - 1;
        for length in shortest + 1..=longest {
            let after = (limit[length - 1] + 1) << 1;
            first[length] = first[length - 1] + count[length - 1];
            // Lengths that leave no room for the codes they claim can make this wrap in the
            // original; such a code decodes to nonsense there and to an error here.
            limit[length] = (after + count[length]).wrapping_sub(1);
            base[length] = after.wrapping_sub(first[length]);
        }
        let mut inorder = vec![0usize; lengths.len()];
        for (symbol, length) in lengths.iter().enumerate() {
            if *length != 0 {
                inorder[first[*length as usize]] = symbol;
                first[*length as usize] += 1;
            }
        }
        Ok(Code { inorder, base, limit, shortest, longest })
    }

    fn symbol(&self, bits: &mut Bits) -> Result<usize, Bad> {
        let mut code = 0usize;
        for length in 1..=self.longest {
            code = (code << 1) | bits.bit()? as usize;
            if length >= self.shortest && code <= self.limit[length] {
                return code.checked_sub(self.base[length]).and_then(|at| self.inorder.get(at)).copied().ok_or("a packed section has a code that stands for nothing");
            }
        }
        Err("a packed section has a code that stands for nothing")
    }
}

/// Decodes `count` values that were coded as places in a list whose used entries move to the
/// front, with runs of the front entry coded as binary numbers of two "repeat" symbols.
/// With `again` set, a value is zero without being coded wherever the value `again` places
/// before it is zero (the later tables of a section have no code where the first has none).
fn moved_to_front(bits: &mut Bits, code: &Code, front: &mut [u8], count: usize, again: usize) -> Result<Vec<u8>, Bad> {
    let mut values = Vec::with_capacity(count);
    let (mut repeat, mut place, mut shift) = (0usize, 0usize, 0u32);
    while values.len() < count {
        let n = values.len();
        if again != 0 && n >= again && values[n - again] == 0 {
            values.push(0);
        } else if repeat != 0 {
            values.push(front[0]);
            repeat -= 1;
        } else if place != 0 {
            let value = *front.get(place).ok_or("a packed section has a code that stands for nothing")?;
            front.copy_within(0..place, 1);
            front[0] = value;
            values.push(value);
            place = 0;
        } else {
            let symbol = code.symbol(bits)?;
            if symbol <= RUN_1 {
                repeat = (symbol + 1).checked_shl(shift).filter(|run| *run <= count).ok_or("a packed section repeats a value too often")?;
                shift += 1;
            } else {
                place = symbol - 1;
                shift = 0;
            }
        }
    }
    if repeat != 0 {
        return Err("a packed section repeats a value too often");
    }
    Ok(values)
}

/// Unpacks a section into `size` bytes; also says how many bytes of `packed` it took.
pub fn unpack(packed: &[u8], size: usize) -> Result<(Vec<u8>, usize), Bad> {
    if size == 0 {
        return Err("a packed section is empty");
    }
    let mut bits = Bits::new(packed);
    let groups = bits.number(3)? + 1;
    // With one table it is used for the whole section; with more, a table is chosen anew
    // after every `stretch` bytes.
    let stretch = if groups > 1 { (bits.number(5)? + 1) * 5 } else { size };
    let stretches = 1 + (size - 1) / stretch;

    // The code the tables' code lengths are written in.
    let coded = bits.number(4)? + BASIC.len() + 2;
    let mut lengths = [0u8; LENGTH_CODES];
    for length in lengths.iter_mut().take(coded) {
        *length = bits.number(4)? as u8;
    }
    let length_code = Code::new(&lengths, MAX_LENGTH_CODE)?;
    let mut front = [0u8; 1 + BASIC.len() + EXTRA.len()];
    front[1..1 + BASIC.len()].copy_from_slice(&BASIC);
    front[1 + BASIC.len()..].copy_from_slice(&EXTRA);
    // The tables: the code length of every byte value, for each of them.
    let lengths = moved_to_front(&mut bits, &length_code, &mut front, ALPHABET * groups, ALPHABET)?;
    let tables: Vec<Code> = lengths.chunks(ALPHABET).map(|table| Code::new(table, MAX_CODE)).collect::<Result<_, _>>()?;
    debug_assert!(tables.len() == groups && groups <= MAX_GROUPS);

    // Which table each stretch uses.
    let chosen = if groups > 1 {
        let mut lengths = [0u8; MAX_GROUPS + 1];
        let mut front = [0u8; MAX_GROUPS + 1];
        for group in 0..=groups {
            lengths[group] = bits.number(3)? as u8;
            front[group] = group as u8;
        }
        let choice_code = Code::new(&lengths[..=groups], MAX_CHOICE_CODE)?;
        moved_to_front(&mut bits, &choice_code, &mut front[..groups], stretches, 0)?
    } else {
        vec![0; stretches]
    };

    let mut out = Vec::with_capacity(size);
    for table in chosen {
        let table = tables.get(table as usize).ok_or("a packed section chooses a table it does not have")?;
        for _ in 0..stretch.min(size - out.len()) {
            out.push(table.symbol(&mut bits)? as u8);
        }
    }
    Ok((out, bits.at))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes bits the way a section holds them.
    #[derive(Default)]
    struct Writer {
        bytes: Vec<u8>,
        used: u8,
    }

    impl Writer {
        fn number(&mut self, bits: usize, value: usize) {
            for bit in (0..bits).rev() {
                if self.used == 0 {
                    self.bytes.push(0);
                }
                *self.bytes.last_mut().unwrap() |= ((value >> bit & 1) as u8) << self.used;
                self.used = (self.used + 1) % 8;
            }
        }
    }

    #[test]
    fn a_section_that_ends_early_or_says_nonsense_is_an_error() {
        assert!(unpack(&[], 10).is_err());
        assert!(unpack(&[0xff; 4], 10).is_err());
        assert!(unpack(&[0, 0, 0, 0], 0).is_err());
        // Whole sections are unpacked in vcdiff.rs, from patches xdelta3 made. Here: any bytes
        // at all come back as an error or as a section, never as a crash.
        let mut state = 12345u32;
        for round in 0..3000 {
            let bytes: Vec<u8> = (0..(round % 300) + 1)
                .map(|_| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (state >> 16) as u8
                })
                .collect();
            if let Ok((out, used)) = unpack(&bytes, 1 + round % 700) {
                assert!(out.len() == 1 + round % 700 && used <= bytes.len());
            }
        }
    }

    #[test]
    fn bits_come_lowest_first_and_numbers_highest_first() {
        let mut bits = Bits::new(&[0b0000_0110, 0b1000_0000]);
        assert_eq!(bits.number(3).unwrap(), 0b011);
        assert_eq!(bits.number(5).unwrap(), 0);
        assert_eq!(bits.number(8).unwrap(), 1);
        assert!(bits.bit().is_err());
        let mut w = Writer::default();
        w.number(3, 0b011);
        w.number(13, 1);
        assert_eq!(w.bytes, [0b0000_0110, 0b1000_0000]);
    }

    #[test]
    fn a_code_is_read_back_from_its_lengths() {
        // Lengths 1, 2, 2 give the codes 0, 10, 11.
        let code = Code::new(&[1, 2, 2], 7).unwrap();
        let mut w = Writer::default();
        for (bits, value) in [(2, 0b10), (1, 0), (2, 0b11), (1, 0)] {
            w.number(bits, value);
        }
        let mut bits = Bits::new(&w.bytes);
        let symbols: Vec<usize> = (0..4).map(|_| code.symbol(&mut bits).unwrap()).collect();
        assert_eq!(symbols, [1, 0, 2, 0]);
        // A code no symbol has, and a length that is not allowed.
        let sparse = Code::new(&[2, 0, 0], 7).unwrap();
        assert!(sparse.symbol(&mut Bits::new(&[0xff])).is_err());
        assert!(Code::new(&[9], 7).is_err());
        assert!(Code::new(&[0, 0], 7).unwrap().symbol(&mut Bits::new(&[0])).is_err());
    }

    #[test]
    fn values_move_to_the_front_and_repeat() {
        // Symbols: 0 and 1 repeat the front entry, symbol n (2 or more) is place n - 1.
        let code = Code::new(&[2, 2, 2, 2], 7).unwrap();
        let mut w = Writer::default();
        // place 2 (the 30), then repeat once and twice: 1 + 2*2 = 5 more of it, then place 1.
        for symbol in [3, 0, 1, 2] {
            w.number(2, symbol);
        }
        let mut front = [10, 20, 30];
        let values = moved_to_front(&mut Bits::new(&w.bytes), &code, &mut front, 7, 0).unwrap();
        assert_eq!(values, [30, 30, 30, 30, 30, 30, 10]);
        assert_eq!(front, [10, 30, 20]);
        // A repeat that runs past the end, and a place the list does not have.
        let mut front = [10, 20, 30];
        assert!(moved_to_front(&mut Bits::new(&w.bytes), &code, &mut front, 4, 0).is_err());
        let mut short = [10, 20];
        assert!(moved_to_front(&mut Bits::new(&w.bytes), &code, &mut short, 7, 0).is_err());
    }
}
