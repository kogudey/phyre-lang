//! What the tests of the `pplc` command share.

pub mod client;

/// The compiler under test: this crate's `pplc` or, when `PPLC_TEST_BIN`
/// is set, the one it names. `tools/test-selfhost.sh` runs the tests this
/// way with the compiler written in PPL.
pub fn pplc_bin() -> String {
    std::env::var("PPLC_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_pplc").into())
}

/// Messages without the warnings about names that nothing uses (section 4.9), each with the
/// lines of the source under it. The programs of many tests keep what they make for nothing.
#[allow(dead_code)]
pub fn without_unused(text: &str) -> String {
    let mut out = String::new();
    let mut below = false;
    for line in text.split_inclusive('\n') {
        if line.contains(": warning: ") && line.trim_end().ends_with("(section 4.9)") {
            below = true;
        } else if !(below && line.starts_with("    ")) {
            below = false;
            out.push_str(line);
        }
    }
    out
}
