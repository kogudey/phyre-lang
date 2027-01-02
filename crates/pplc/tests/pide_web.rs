//! pide as one page (`pide_web/`): it builds, so the library has nothing that a page lacks in what
//! pide uses. What the page does is tested with node, by `tools/ppljs-tests/page/run.sh`.
//!
//! The page needs pide's sources beside this repository, and the compiler written in PPL, which
//! `PPLC_TEST_BIN` names; without one of them there is nothing to test.

use std::path::Path;
use std::process::Command;

#[test]
fn pide_builds_as_a_page() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let Ok(pplc) = std::env::var("PPLC_TEST_BIN") else {
        eprintln!("left out: PPLC_TEST_BIN is not set");
        return;
    };
    if !root.join("../pide/window.ppl").exists() {
        eprintln!("left out: there is no ../pide");
        return;
    }
    let page = std::env::temp_dir().join(format!("pide-{}.html", std::process::id()));
    let out = Command::new("bash").arg(root.join("pide_web/build.sh")).arg(pplc).arg(&page).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = std::fs::read_to_string(&page).unwrap();
    let _ = std::fs::remove_file(&page);
    // With the Turkish of pide, and that of the page's own texts.
    assert!(text.contains("Kitaplık") && text.contains("Tar aç"), "the page has no Turkish");
}
