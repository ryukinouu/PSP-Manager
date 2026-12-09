//! Unpacks the sections of an xdelta patch made with `xdelta3 -S lzma`. xdelta3 writes each
//! kind of section (data, instructions, addresses) as one .xz stream that runs through the
//! whole patch: after every section the packer is flushed, and it is never ended. So the first
//! section of a kind starts with the stream's header, and every later one goes on where the
//! one before it stopped.

use lzma_rust2::{Action, Lzma2Stream};

/// What was wrong, for `Error::Damaged`.
type Bad = &'static str;

const MAGIC: [u8; 6] = [0xfd, b'7', b'z', b'X', b'Z', 0];
/// The filter number of LZMA2 in an .xz stream.
const LZMA2: u64 = 0x21;
/// xdelta3 asks for 64 MB at most (`-9`); a stream that wants more than this is not one of its.
const MAX_DICTIONARY: u32 = 256 * 1024 * 1024;

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(bytes);
    crc.sum()
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// A number as .xz writes it: seven bits a byte, the lowest first.
fn number(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in 0..9 {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value |= ((byte & 0x7f) as u64) << (shift * 7);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Reads the start of an .xz stream: the stream's header and the header of its one block.
/// Gives how long the two are and the size of the dictionary the block was packed with.
fn header(bytes: &[u8]) -> Result<(usize, u32), Bad> {
    const NOT_XZ: Bad = "a packed section is not the .xz stream it should be";
    if bytes.len() < 12 || bytes[..6] != MAGIC || bytes[6] != 0 || crc32(&bytes[6..8]) != le32(&bytes[8..12]) {
        return Err(NOT_XZ);
    }
    let block = &bytes[12..];
    let len = (*block.first().ok_or(NOT_XZ)? as usize + 1) * 4;
    if block[0] == 0 || block.len() < len || crc32(&block[..len - 4]) != le32(&block[len - 4..len]) {
        return Err(NOT_XZ);
    }
    let flags = block[1];
    // One filter, and none of the bits that are kept for later versions.
    if flags & 0x3f != 0 {
        return Err("a packed section uses a filter this app does not have");
    }
    let mut at = 2;
    for bit in [0x40, 0x80] {
        // The block's sizes, if it gives them: not needed, as the block never ends.
        if flags & bit != 0 {
            number(block, &mut at).ok_or(NOT_XZ)?;
        }
    }
    let filter = number(block, &mut at).ok_or(NOT_XZ)?;
    let properties = number(block, &mut at).ok_or(NOT_XZ)?;
    let size = *block.get(at).ok_or(NOT_XZ)?;
    if filter != LZMA2 || properties != 1 || size > 40 || at + 1 > len - 4 {
        return Err("a packed section uses a filter this app does not have");
    }
    let dictionary = if size == 40 { u32::MAX } else { (2 | (size as u32 & 1)) << (size / 2 + 11) };
    if dictionary > MAX_DICTIONARY {
        return Err("a packed section asks for more memory than xdelta3 ever uses");
    }
    Ok((12 + len, dictionary))
}

/// The sections of one kind, as they come.
#[derive(Default)]
pub struct Xz {
    stream: Option<Lzma2Stream>,
    /// Bytes of the stream that the unpacker has not taken yet.
    waiting: Vec<u8>,
}

impl Xz {
    /// Unpacks the next section into `size` bytes.
    pub fn unpack(&mut self, packed: &[u8], size: usize) -> Result<Vec<u8>, Bad> {
        self.waiting.extend_from_slice(packed);
        if self.stream.is_none() {
            let (len, dictionary) = header(&self.waiting)?;
            self.waiting.drain(..len);
            self.stream = Some(Lzma2Stream::new(dictionary));
        }
        let Some(stream) = &mut self.stream else { return Err("a packed section is damaged") };
        let mut out = vec![0u8; size];
        let (mut taken, mut made) = (0, 0);
        while made < size {
            let step = stream.process(&self.waiting[taken..], &mut out[made..], Action::Run).map_err(|_| "a packed section is damaged")?;
            taken += step.bytes_consumed;
            made += step.bytes_produced;
            if step.bytes_consumed == 0 && step.bytes_produced == 0 {
                return Err("a packed section ends too early");
            }
        }
        self.waiting.drain(..taken);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The headers liblzma writes for a stream with one LZMA2 block and no check, as xdelta3
    /// asks for it: `size` is the dictionary's size as .xz codes it.
    fn headers(size: u8) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend([0, 0]);
        bytes.extend(crc32(&[0, 0]).to_le_bytes());
        let block = [2, 0, LZMA2 as u8, 1, size, 0, 0, 0];
        bytes.extend(block);
        bytes.extend(crc32(&block).to_le_bytes());
        bytes
    }

    #[test]
    fn the_stream_header_is_read() {
        assert_eq!(header(&headers(0)), Ok((24, 4096)));
        // 22 is 8 MB, what xdelta3 asks for at its usual level.
        assert_eq!(header(&headers(22)), Ok((24, 8 * 1024 * 1024)));
        assert_eq!(header(&headers(23)), Ok((24, 12 * 1024 * 1024)));
        assert!(header(&headers(40)).is_err(), "more memory than any patch needs");
        let mut wrong = headers(22);
        wrong[16] = 9;
        assert!(header(&wrong).is_err(), "the header's checksum is checked");
        assert!(header(&headers(22)[..20]).is_err());
        assert!(header(b"not an xz stream at all").is_err());
    }

    #[test]
    fn sections_go_on_from_one_to_the_next() {
        // LZMA2 can hold bytes as they are: a chunk that starts with 1 (and resets the
        // dictionary) or 2, then the chunk's length less one. Two sections of one stream.
        let mut first = headers(22);
        first.extend([1, 0, 4]);
        first.extend(b"hello");
        let second = [&[2u8, 0, 6][..], b" there!"].concat();
        let mut xz = Xz::default();
        assert_eq!(xz.unpack(&first, 5).unwrap(), b"hello");
        assert_eq!(xz.unpack(&second, 7).unwrap(), b" there!");
        // More is asked for than the section holds; the stream is spent after that.
        assert!(xz.unpack(&[2, 0, 0, b'x'], 2).is_err());
        assert!(Xz::default().unpack(&second, 7).is_err(), "a stream starts with its header");
    }
}
