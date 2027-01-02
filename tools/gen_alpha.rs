//! Writes the Unicode Alphabetic table of the C runtime
//! (crates/ppl_codegen_c/runtime/ppl_alpha.h) from Rust's own
//! `char::is_alphabetic`, so `string.is_letter()` agrees with the Rust
//! lexer.
//!
//! Run: rustc -O tools/gen_alpha.rs -o /tmp/gen_alpha && /tmp/gen_alpha > crates/ppl_codegen_c/runtime/ppl_alpha.h

fn main() {
    let mut ranges: Vec<(u32, u32)> = vec![];
    for c in 0u32..=0x10FFFF {
        let Some(ch) = char::from_u32(c) else { continue };
        if !ch.is_alphabetic() {
            continue;
        }
        if let Some(last) = ranges.last_mut() {
            if last.1 + 1 == c {
                last.1 = c;
                continue;
            }
        }
        ranges.push((c, c));
    }
    let (a, b, c) = char::UNICODE_VERSION;
    println!("/* Unicode {}.{}.{} Alphabetic, written by tools/gen_alpha.rs. */\n", a, b, c);
    println!("typedef struct {{ uint32_t lo, hi; }} ppl_alpha_range;\n");
    println!("PPL_UNUSED static const ppl_alpha_range ppl_alpha_ranges[] = {{");
    for (lo, hi) in &ranges {
        println!("    {{0x{:X}, 0x{:X}}},", lo, hi);
    }
    println!("}};");
}
