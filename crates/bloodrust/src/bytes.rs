//! Zero-copy byte helpers: hex codec, little-endian reads and a stack buffer.

use core::fmt;
use core::ops::Deref;

/// Errors returned by [`hex_decode_into`] and [`hex_encode_into`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexError {
    /// Input has an odd number of hex digits.
    OddLength {
        /// Length of the input slice.
        len: usize,
    },
    /// Input contains a byte that is not an ASCII hex digit.
    InvalidChar {
        /// Index of the offending byte.
        index: usize,
        /// The offending byte.
        byte: u8,
    },
    /// Destination slice is too small.
    BufferTooSmall {
        /// Bytes required.
        needed: usize,
        /// Bytes available.
        available: usize,
    },
}

impl fmt::Display for HexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HexError::OddLength { len } => write!(f, "hex input has odd length {len}"),
            HexError::InvalidChar { index, byte } => {
                write!(f, "invalid hex digit 0x{byte:02x} at index {index}")
            }
            HexError::BufferTooSmall { needed, available } => {
                write!(f, "output buffer too small: need {needed} bytes, have {available}")
            }
        }
    }
}

impl std::error::Error for HexError {}

#[inline]
const fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[inline]
const fn hex_digit(value: u8) -> u8 {
    const TABLE: &[u8; 16] = b"0123456789abcdef";
    TABLE[value as usize]
}

/// Decodes ASCII hex into `out`, returning the number of bytes written.
///
/// Accepts upper and lower case digits. Validation order is: odd input
/// length, then output capacity, then digit validity. `out` may be larger than
/// needed; only the first `input.len() / 2` bytes are written.
///
/// # Example
///
/// ```
/// use bloodrust::bytes::hex_decode_into;
///
/// let mut out = [0u8; 4];
/// let n = hex_decode_into(b"deadBEEF", &mut out).unwrap();
/// assert_eq!(&out[..n], &[0xde, 0xad, 0xbe, 0xef]);
/// ```
#[inline]
pub fn hex_decode_into(input: &[u8], out: &mut [u8]) -> Result<usize, HexError> {
    if input.len() % 2 != 0 {
        return Err(HexError::OddLength { len: input.len() });
    }
    let needed = input.len() / 2;
    if out.len() < needed {
        return Err(HexError::BufferTooSmall {
            needed,
            available: out.len(),
        });
    }
    let mut i = 0;
    while i < needed {
        let hi_byte = input[2 * i];
        let lo_byte = input[2 * i + 1];
        let Some(hi) = hex_val(hi_byte) else {
            return Err(HexError::InvalidChar {
                index: 2 * i,
                byte: hi_byte,
            });
        };
        let Some(lo) = hex_val(lo_byte) else {
            return Err(HexError::InvalidChar {
                index: 2 * i + 1,
                byte: lo_byte,
            });
        };
        out[i] = (hi << 4) | lo;
        i += 1;
    }
    Ok(needed)
}

/// Encodes bytes as lower-case ASCII hex into `out`, returning bytes written.
///
/// # Example
///
/// ```
/// use bloodrust::bytes::hex_encode_into;
///
/// let mut out = [0u8; 8];
/// let n = hex_encode_into(&[0xde, 0xad, 0xbe, 0xef], &mut out).unwrap();
/// assert_eq!(&out[..n], b"deadbeef");
/// ```
#[inline]
pub fn hex_encode_into(input: &[u8], out: &mut [u8]) -> Result<usize, HexError> {
    let needed = input.len().checked_mul(2).expect("hex output length overflow");
    if out.len() < needed {
        return Err(HexError::BufferTooSmall {
            needed,
            available: out.len(),
        });
    }
    let mut i = 0;
    while i < input.len() {
        let byte = input[i];
        out[2 * i] = hex_digit(byte >> 4);
        out[2 * i + 1] = hex_digit(byte & 0x0f);
        i += 1;
    }
    Ok(needed)
}

/// Reads a little-endian `u64` from `src` without bounds checking.
///
/// # Safety
///
/// `src` must be non-null and valid for reads of 8 bytes. The read is
/// unaligned, so any address alignment is accepted.
///
/// Prefer the safe wrappers [`u64_le`] or [`u64_le_at`] unless profiling has
/// shown the bounds check matters.
// SAFETY: the caller upholds the pointer validity contract documented above.
#[inline]
pub unsafe fn u64_le_unchecked(src: *const u8) -> u64 {
    // SAFETY: the caller guarantees 8 readable bytes at `src`; read_unaligned
    // accepts any alignment.
    crate::verified_unsafe!(
        "SAFETY: caller guarantees 8 readable bytes at src and read_unaligned accepts any alignment",
        [!src.is_null()],
        u64::from_le(core::ptr::read_unaligned(src.cast::<u64>()))
    )
}

/// Safe little-endian `u64` read from the start of `bytes`.
///
/// Returns `None` when fewer than 8 bytes are available.
#[inline]
pub fn u64_le(bytes: &[u8]) -> Option<u64> {
    u64_le_at(bytes, 0)
}

/// Safe little-endian `u64` read at `offset`.
///
/// Returns `None` when `offset + 8` exceeds `bytes.len()` or overflows.
#[inline]
pub fn u64_le_at(bytes: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    if end > bytes.len() {
        return None;
    }
    let ptr = bytes.as_ptr();
    // SAFETY: `end <= bytes.len()` proves that `bytes[offset..offset + 8]`
    // is inside the slice, so `ptr.add(offset)` is valid for 8 byte reads.
    Some(crate::verified_unsafe!(
        "SAFETY: end <= bytes.len() proves 8 readable bytes at offset",
        [end <= bytes.len(), offset + 8 == end],
        u64_le_unchecked(ptr.add(offset))
    ))
}

/// Fixed-capacity byte buffer that lives entirely on the stack.
///
/// Push and extend operations fail atomically: on overflow they return
/// `false` and leave the buffer unchanged.
///
/// # Example
///
/// ```
/// use bloodrust::bytes::StackBuf;
///
/// let mut buf = StackBuf::<16>::new();
/// assert!(buf.push(b'h'));
/// assert!(buf.extend_from_slice(b"ello"));
/// assert_eq!(buf.as_str(), Some("hello"));
/// assert!(!buf.extend_from_slice(&[b'!'; 32]));
/// assert_eq!(buf.len(), 5);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    /// Creates an empty buffer.
    #[inline]
    pub const fn new() -> Self {
        Self { buf: [0; N], len: 0 }
    }

    /// Number of bytes stored.
    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Compile-time capacity `N`.
    #[inline]
    pub const fn capacity(&self) -> usize {
        N
    }

    /// Returns `true` when no bytes are stored.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns `true` when no more bytes can be appended.
    #[inline]
    pub const fn is_full(&self) -> bool {
        self.len == N
    }

    /// Stored bytes as a slice.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    /// Stored bytes as a mutable slice.
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        &mut self.buf[..self.len]
    }

    /// Stored bytes interpreted as UTF-8, if valid.
    #[inline]
    pub fn as_str(&self) -> Option<&str> {
        core::str::from_utf8(self.as_slice()).ok()
    }

    /// Empties the buffer without touching its storage.
    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Appends one byte. Returns `false` without change when full.
    #[inline]
    pub fn push(&mut self, byte: u8) -> bool {
        if self.len == N {
            return false;
        }
        self.buf[self.len] = byte;
        self.len += 1;
        true
    }

    /// Appends a slice. Returns `false` without change when it does not fit.
    #[inline]
    pub fn extend_from_slice(&mut self, bytes: &[u8]) -> bool {
        let Some(end) = self.len.checked_add(bytes.len()) else {
            return false;
        };
        if end > N {
            return false;
        }
        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
        true
    }
}

impl<const N: usize> Default for StackBuf<N> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Deref for StackBuf<N> {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl<const N: usize> AsRef<[u8]> for StackBuf<N> {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_mixed_case_hex() {
        let mut out = [0u8; 8];
        let n = hex_decode_into(b"00ffA5b6C7d8E9F0", &mut out).unwrap();
        assert_eq!(n, 8);
        assert_eq!(out, [0x00, 0xff, 0xa5, 0xb6, 0xc7, 0xd8, 0xe9, 0xf0]);
    }

    #[test]
    fn decodes_empty_input() {
        let mut out = [0u8; 0];
        assert_eq!(hex_decode_into(b"", &mut out), Ok(0));
    }

    #[test]
    fn decode_reports_odd_length() {
        let mut out = [0u8; 4];
        assert_eq!(hex_decode_into(b"abc", &mut out), Err(HexError::OddLength { len: 3 }));
    }

    #[test]
    fn decode_reports_small_buffer_before_digit_errors() {
        let mut out = [0u8; 1];
        assert_eq!(
            hex_decode_into(b"zzzz", &mut out),
            Err(HexError::BufferTooSmall {
                needed: 2,
                available: 1
            })
        );
    }

    #[test]
    fn decode_reports_first_invalid_digit() {
        let mut out = [0u8; 4];
        assert_eq!(
            hex_decode_into(b"0g", &mut out),
            Err(HexError::InvalidChar { index: 1, byte: b'g' })
        );
        assert_eq!(
            hex_decode_into(b"00 1", &mut out),
            Err(HexError::InvalidChar { index: 2, byte: b' ' })
        );
        assert_eq!(hex_decode_into(b"001", &mut out), Err(HexError::OddLength { len: 3 }));
        assert_eq!(
            hex_decode_into(b"001g", &mut out),
            Err(HexError::InvalidChar { index: 3, byte: b'g' })
        );
    }

    #[test]
    fn encode_and_decode_roundtrip() {
        let data: Vec<u8> = (0u8..=255).collect();
        let mut encoded = vec![0u8; data.len() * 2];
        let n = hex_encode_into(&data, &mut encoded).unwrap();
        assert_eq!(n, 512);
        assert_eq!(&encoded[..4], b"0001");
        assert_eq!(&encoded[508..], b"feff");
        let mut decoded = vec![0u8; data.len()];
        let m = hex_decode_into(&encoded, &mut decoded).unwrap();
        assert_eq!(m, data.len());
        assert_eq!(decoded, data);
    }

    #[test]
    fn encode_reports_small_buffer() {
        assert_eq!(
            hex_encode_into(&[1, 2], &mut [0u8; 3]),
            Err(HexError::BufferTooSmall {
                needed: 4,
                available: 3
            })
        );
    }

    #[test]
    fn error_display_is_human_readable() {
        assert_eq!(HexError::OddLength { len: 3 }.to_string(), "hex input has odd length 3");
        assert_eq!(
            HexError::InvalidChar { index: 2, byte: b'x' }.to_string(),
            "invalid hex digit 0x78 at index 2"
        );
        assert_eq!(
            HexError::BufferTooSmall {
                needed: 4,
                available: 2
            }
            .to_string(),
            "output buffer too small: need 4 bytes, have 2"
        );
    }

    #[test]
    fn u64_le_reads_expected_value() {
        let bytes = [0xEF, 0xBE, 0xAD, 0xDE, 0x0B, 0xAD, 0xF0, 0x0D];
        assert_eq!(u64_le(&bytes), Some(0x0DF0_AD0B_DEAD_BEEF));
        assert_eq!(u64_le(&[1, 2, 3]), None);
        assert_eq!(u64_le(&[]), None);
    }

    #[test]
    fn u64_le_at_respects_offset_and_bounds() {
        let bytes = [9, 1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(u64_le_at(&bytes, 0), Some(265));
        assert_eq!(u64_le_at(&bytes, 1), Some(1));
        assert_eq!(u64_le_at(&bytes, 9), Some(2));
        assert_eq!(u64_le_at(&bytes, 10), None);
        assert_eq!(u64_le_at(&bytes, 17), None);
        assert_eq!(u64_le_at(&bytes, usize::MAX), None);
    }

    #[test]
    fn u64_le_unchecked_reads_unaligned() {
        let bytes = [0u8, 0xEF, 0xBE, 0xAD, 0xDE, 0x0B, 0xAD, 0xF0, 0x0D, 0];
        let got = crate::verified_unsafe!(
            "SAFETY: bytes has 10 elements and offset 1 leaves 8 readable bytes",
            [bytes.len() >= 9],
            u64_le_unchecked(bytes.as_ptr().add(1))
        );
        assert_eq!(got, 0x0DF0_AD0B_DEAD_BEEF);
    }

    #[test]
    fn stack_buf_push_extend_clear() {
        let mut buf = StackBuf::<8>::new();
        assert!(buf.is_empty());
        assert_eq!(buf.capacity(), 8);
        assert!(buf.extend_from_slice(b"abcd"));
        assert!(buf.push(b'e'));
        assert_eq!(&*buf, b"abcde");
        assert_eq!(buf.as_ref(), b"abcde");
        assert_eq!(buf.len(), 5);
        assert!(!buf.is_full());
        assert!(!buf.extend_from_slice(b"wxyz"));
        assert_eq!(&buf[..], b"abcde", "failed extend must not mutate");
        assert!(buf.extend_from_slice(b"xyz"));
        assert!(buf.is_full());
        assert!(!buf.push(b'!'));
        assert_eq!(buf.as_str(), Some("abcdexyz"));
        buf.as_mut_slice()[0] = b'A';
        assert_eq!(buf.as_str(), Some("Abcdexyz"));
        buf.clear();
        assert!(buf.is_empty());
        assert_eq!(buf.as_str(), Some(""));
    }

    #[test]
    fn stack_buf_zero_capacity_and_invalid_utf8() {
        let mut zero = StackBuf::<0>::new();
        assert!(zero.is_empty());
        assert!(zero.is_full());
        assert!(!zero.push(1));
        assert!(zero.extend_from_slice(&[]));
        let mut bad = StackBuf::<4>::new();
        assert!(bad.extend_from_slice(&[0xff, 0xfe]));
        assert_eq!(bad.as_str(), None);
        assert_eq!(bad.as_slice(), &[0xff, 0xfe]);
    }
}
