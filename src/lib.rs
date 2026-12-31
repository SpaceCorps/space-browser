//! Experimental byte scanning primitives for a future HTML tokenizer.
//! This is not an HTML parser or web engine.

/// Locate the next markup or character-reference opener.
///
/// These are two important delimiters in HTML's data state. The caller must
/// still implement the complete tokenizer state machine, including NUL and
/// other states; this helper does not validate HTML or decode UTF-8.
pub fn next_html_special(bytes: &[u8]) -> Option<usize> {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: Runtime detection guarantees the required CPU/OS state.
        return unsafe { x86::next_html_special_avx2(bytes) };
    }
    scalar(bytes)
}

fn scalar(bytes: &[u8]) -> Option<usize> {
    bytes.iter().position(|&b| b == b'<' || b == b'&')
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod x86 {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::*;

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn next_html_special_avx2(bytes: &[u8]) -> Option<usize> {
        let lt = _mm256_set1_epi8(b'<' as i8);
        let amp = _mm256_set1_epi8(b'&' as i8);
        let mut blocks = bytes.chunks_exact(32);
        for (i, block) in blocks.by_ref().enumerate() {
            // SAFETY: chunks_exact gives a full 32-byte initialized block; the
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
        let tail = blocks.remainder();
        super::scalar(tail).map(|pos| bytes.len() - tail.len() + pos)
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
                for delimiter in [b'<', b'&'] {
                    let mut marked = input.clone();
                    marked[offset] = delimiter;
                    assert_eq!(next_html_special(&marked), scalar(&marked));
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
