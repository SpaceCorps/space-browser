//! Dependency-free browser parsing foundation with runtime-dispatched byte scanning.
//! This is not yet a complete standards-conforming web engine.

/// Locate the next markup or character-reference opener.
///
/// These are two important delimiters in HTML's data state. The caller must
/// still implement the complete tokenizer state machine, including NUL and
/// other states; this helper does not validate HTML or decode UTF-8.
pub fn next_html_special(bytes: &[u8]) -> Option<usize> {
    Scanner::new(true).scan(bytes, b'<', b'&')
}
/// A tokenizer resolves CPU features once rather than rechecking for every HTML delimiter.
/// The private flag can only be set by actual runtime feature detection.
pub(crate) struct Scanner {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    avx2: bool,
}
impl Scanner {
    pub(crate) fn new(auto: bool) -> Self {
        let _ = auto;
        Self {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            avx2: auto && std::arch::is_x86_feature_detected!("avx2"),
        }
    }
    #[inline]
    pub(crate) fn scan(&self, bytes: &[u8], first: u8, second: u8) -> Option<usize> {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        if self.avx2 && bytes.len() >= 36 {
            // Adjacent tags and short data runs often hit the delimiter immediately.
            // Avoid AVX2 function entry for these, then scan complete vector blocks.
            let (prefix, tail) = bytes.split_at(4);
            if let Some(i) = scalar_pair(prefix, first, second) {
                return Some(i);
            }
            // SAFETY: Scanner construction performed actual runtime AVX2/OS detection.
            return unsafe { x86::next_pair_avx2(tail, first, second) }.map(|n| n + 4);
        }
        scalar_pair(bytes, first, second)
    }
}
#[cfg(test)]
fn scan_pair(bytes: &[u8], first: u8, second: u8, auto: bool) -> Option<usize> {
    Scanner::new(auto).scan(bytes, first, second)
}
fn scalar_pair(bytes: &[u8], first: u8, second: u8) -> Option<usize> {
    bytes.iter().position(|&b| b == first || b == second)
}
#[cfg(test)]
fn scalar(bytes: &[u8]) -> Option<usize> {
    scalar_pair(bytes, b'<', b'&')
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod x86 {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::*;

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn next_pair_avx2(bytes: &[u8], first: u8, second: u8) -> Option<usize> {
        let lt = _mm256_set1_epi8(first as i8);
        let amp = _mm256_set1_epi8(second as i8);
        let (blocks, tail) = bytes.as_chunks::<32>();
        for (i, block) in blocks.iter().enumerate() {
            // SAFETY: as_chunks gives a full 32-byte initialized block; the
            // unaligned load has no alignment requirement and stays in bounds.
            let lane = unsafe { _mm256_loadu_si256(block.as_ptr().cast()) };
            let mask = _mm256_movemask_epi8(_mm256_or_si256(
                _mm256_cmpeq_epi8(lane, lt),
                _mm256_cmpeq_epi8(lane, amp),
            )) as u32;
            if mask != 0 {
                return Some(i * 32 + mask.trailing_zeros() as usize);
            }
        }
        super::scalar_pair(tail, first, second).map(|pos| bytes.len() - tail.len() + pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanner_matches_portable_reference_at_boundaries() {
        for len in 0..=96 {
            let input = vec![b'x'; len];
            assert_eq!(next_html_special(&input), None);
            for offset in 0..len {
                for delimiter in *b"<&" {
                    let mut marked = input.clone();
                    marked[offset] = delimiter;
                    assert_eq!(next_html_special(&marked), scalar(&marked));
                }
            }
        }
    }

    #[test]
    fn normalization_pair_matches_scalar_at_all_offsets() {
        for len in 0..=96 {
            let plain = vec![b'a'; len];
            for i in 0..len {
                for control in [b'\r', 0] {
                    let mut data = plain.clone();
                    data[i] = control;
                    assert_eq!(
                        scan_pair(&data, b'\r', 0, true),
                        scan_pair(&data, b'\r', 0, false)
                    );
                }
            }
        }
    }

    #[test]
    fn scanner_returns_first_delimiter_in_arbitrary_bytes() {
        let bytes: Vec<u8> = (0..=255).collect();
        for start in 0..bytes.len() {
            assert_eq!(next_html_special(&bytes[start..]), scalar(&bytes[start..]));
        }
        assert_eq!(next_html_special(b"abc&first<second"), Some(3));
        assert_eq!(next_html_special(b"abc<first&second"), Some(3));
        assert_eq!(next_html_special("hello Unicode 🌍&".as_bytes()), Some(18));
    }
}

pub mod html;

pub mod css;

pub mod image_fit;
/// Deterministic bounded normal-flow layout and local display list.
pub mod layout;
pub mod rounded_geometry;
