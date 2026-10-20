//! Emit the pinned engine's nontrivial simple-fold equivalence classes.
use regex_syntax::hir::{ClassUnicode, ClassUnicodeRange};
fn main() {
    for p in 0..=0x10ffff {
        if let Some(c) = char::from_u32(p) {
            let mut class = ClassUnicode::new([ClassUnicodeRange::new(c, c)]);
            class.case_fold_simple();
            let points: Vec<_> = class
                .ranges()
                .iter()
                .flat_map(|r| u32::from(r.start())..=u32::from(r.end()))
                .collect();
            if points.len() > 1 {
                println!(
                    "{p}:{}",
                    points
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                );
            }
        }
    }
}
