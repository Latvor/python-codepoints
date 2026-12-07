//! Dedicated structural, boundary, and digest witness for the checked-in
//! CPython 3.14 / Unicode 16.0.0 lowercase and final-sigma tables in `src/lowercase.rs`.
#![allow(dead_code)]
#[path = "../src/lowercase.rs"]
mod lowercase;

use python_codepoints::PyString;

const SURROGATE_START: u32 = 0xd800;
const SURROGATE_END: u32 = 0xdfff;
const MAX_CODEPOINT: u32 = 0x10ffff;

const LOWERCASE_RANGES_SHA256: &str =
    "b7ea9f58f8cfe7702415d5373c3bf558087412f99861dd39543462b2e5db4484";
const SIGMA_CONTEXT_RANGES_SHA256: &str =
    "59bc15ef9105fef515fa0ad8576085867d1a7b8a78d4c1d35a885eb84da6629a";

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

#[test]
fn lowercase_ranges_structural_invariants_and_digest() {
    let table = lowercase::LOWERCASE_RANGES;
    assert_eq!(table.len(), 186);
    let mut prev_end: Option<u32> = None;
    let mut buf = Vec::with_capacity(table.len() * 16);
    for &(start, end, stride, delta) in table {
        assert!(
            start <= end,
            "reversed lowercase range ({start:#x}, {end:#x})"
        );
        assert!(end <= MAX_CODEPOINT, "lowercase range exceeds Unicode max");
        assert!(
            end < SURROGATE_START || start > SURROGATE_END,
            "lowercase range ({start:#x}, {end:#x}) overlaps surrogates"
        );
        assert!(stride > 0, "stride must be positive at {start:#x}");
        assert_eq!(
            (end - start) % stride,
            0,
            "range end {end:#x} must align with start {start:#x} and stride {stride}"
        );
        assert_ne!(delta, 0, "identity delta in range ({start:#x}, {end:#x})");
        if let Some(prev) = prev_end {
            assert!(
                prev < start,
                "lowercase ranges not strictly sorted/disjoint ({prev:#x}, {start:#x})"
            );
        }
        let mut p = start;
        loop {
            let mapped = i64::from(p) + i64::from(delta);
            assert!(
                (0..=i64::from(MAX_CODEPOINT)).contains(&mapped),
                "mapped point {mapped} out of range for {p:#x}"
            );
            let mapped_u32 = mapped as u32;
            assert!(
                !(SURROGATE_START..=SURROGATE_END).contains(&mapped_u32),
                "mapped point {mapped_u32:#x} is a surrogate for {p:#x}"
            );
            if p == end {
                break;
            }
            p += stride;
        }
        prev_end = Some(end);
        buf.extend_from_slice(&start.to_le_bytes());
        buf.extend_from_slice(&end.to_le_bytes());
        buf.extend_from_slice(&stride.to_le_bytes());
        buf.extend_from_slice(&delta.to_le_bytes());
    }
    assert_eq!(
        sha256_hex(&buf),
        LOWERCASE_RANGES_SHA256,
        "LOWERCASE_RANGES drifted from CPython 3.14 / Unicode 16.0.0 digest"
    );
}

#[test]
fn sigma_context_ranges_structural_invariants_boundaries_and_digest() {
    let table = lowercase::SIGMA_CONTEXT_RANGES;
    assert_eq!(table.len(), 604);
    let mut prev_end: Option<u32> = None;
    let mut buf = Vec::with_capacity(table.len() * 9);
    for &(start, end, context) in table {
        assert!(start <= end, "reversed sigma range ({start:#x}, {end:#x})");
        assert!(end <= MAX_CODEPOINT, "sigma range exceeds Unicode max");
        assert!(
            end < SURROGATE_START || start > SURROGATE_END,
            "sigma range ({start:#x}, {end:#x}) overlaps surrogates"
        );
        assert!(
            context != lowercase::SigmaContext::Uncased,
            "Uncased should not be stored explicitly at ({start:#x}, {end:#x})"
        );
        if let Some(prev) = prev_end {
            assert!(
                prev < start,
                "sigma ranges not strictly sorted/disjoint ({prev:#x}, {start:#x})"
            );
        }
        prev_end = Some(end);
        // Exercise start and end boundary points through public PyString::lower.
        for &boundary in &[start, end] {
            let mut before_sigma = PyString::from_points(vec![boundary, 0x03a3]).unwrap();
            let lowered_after = before_sigma.lower();
            let expected_sigma = match context {
                lowercase::SigmaContext::Cased => 0x03c2, // preceded by Cased -> final sigma
                lowercase::SigmaContext::Ignorable | lowercase::SigmaContext::Uncased => 0x03c3,
            };
            assert_eq!(
                lowered_after.points().last().copied(),
                Some(expected_sigma),
                "boundary {boundary:#x} prefix sigma behavior mismatch"
            );
            // Ignorable points pass through preceding Cased context (`A` + boundary + Sigma).
            before_sigma = PyString::from_points(vec![0x41, boundary, 0x03a3]).unwrap();
            let bridged = before_sigma.lower();
            assert_eq!(
                bridged.points().last().copied(),
                Some(0x03c2),
                "boundary {boundary:#x} must preserve or supply Cased context before final sigma"
            );
        }
        buf.extend_from_slice(&start.to_le_bytes());
        buf.extend_from_slice(&end.to_le_bytes());
        let tag: u8 = match context {
            lowercase::SigmaContext::Uncased => 0,
            lowercase::SigmaContext::Cased => 1,
            lowercase::SigmaContext::Ignorable => 2,
        };
        buf.push(tag);
    }
    assert_eq!(
        sha256_hex(&buf),
        SIGMA_CONTEXT_RANGES_SHA256,
        "SIGMA_CONTEXT_RANGES drifted from CPython 3.14 / Unicode 16.0.0 digest"
    );
}

#[test]
fn ignorable_over_cased_precedence_and_unicode16_regression_vectors() {
    // Points that are both Case_Ignorable and Cased (e.g. U+02B0 modifier letter,
    // U+0345 combining Greek ypogegrammeni) take Ignorable precedence under
    // CPython 3.14 final-sigma rules.
    for ignorable_cased in ['\u{02b0}', '\u{0345}'] {
        assert_eq!(
            PyString::from(format!("A{ignorable_cased}Σ")).lower(),
            format!("a{ignorable_cased}ς").as_str()
        );
        assert_eq!(
            PyString::from(format!("{ignorable_cased}Σ")).lower(),
            format!("{ignorable_cased}σ").as_str()
        );
        assert_eq!(
            PyString::from(format!("AΣ{ignorable_cased}")).lower(),
            format!("aς{ignorable_cased}").as_str()
        );
        assert_eq!(
            PyString::from(format!("AΣ{ignorable_cased}B")).lower(),
            format!("aσ{ignorable_cased}b").as_str()
        );
    }
    // U+0295 is Cased (not Case_Ignorable) in Unicode 16.0.0 / CPython 3.14,
    // distinguishing Unicode 16 from Unicode 17.
    assert_eq!(PyString::from("\u{0295}Σ").lower(), "\u{0295}ς");
    assert_eq!(PyString::from("AΣ\u{0295}").lower(), "aσ\u{0295}");
    // Unicode 17 additions remain uncased under CPython 3.14 / Unicode 16.0.0.
    assert_eq!(PyString::from("\u{a7ce}").lower(), "\u{a7ce}");
    assert_eq!(PyString::from("\u{16ea0}").lower(), "\u{16ea0}");
}
