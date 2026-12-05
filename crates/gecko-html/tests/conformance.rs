//! Runs html5lib-format `.dat` tree-construction cases through the parser.
//!
//! The upstream html5lib-tests tree-construction files moved to web-platform-tests
//! and could not be vendored; `tests/conformance/*.dat` holds hand-written cases in
//! the same format. Any upstream `.dat` file dropped into `tests/conformance/` or
//! `tests/html5lib/` is picked up automatically (cases with `#script-on`,
//! `#document-fragment`, templates and SVG/MathML are skipped).

use gecko_html::{parse, serialize_html5lib};
use std::path::PathBuf;

/// Non-regression floor: the number of cases that pass today.
const BASELINE: usize = 40;

struct Case {
    data: String,
    expected: String,
    skip: bool,
}

fn parse_dat(text: &str) -> Vec<Case> {
    let mut cases = Vec::new();
    let mut section = "";
    let mut data: Vec<&str> = Vec::new();
    let mut doc: Vec<&str> = Vec::new();
    let mut skip = false;
    let mut have = false;
    let mut flush =
        |data: &mut Vec<&str>, doc: &mut Vec<&str>, skip: &mut bool, have: &mut bool| {
            if *have {
                while doc.last() == Some(&"") {
                    doc.pop();
                }
                let expected = doc.join("\n");
                let skip_case = *skip
                    || expected.contains("<template>")
                    || expected.contains("<svg ")
                    || expected.contains("<math ");
                cases.push(Case {
                    data: data.join("\n"),
                    expected,
                    skip: skip_case,
                });
            }
            data.clear();
            doc.clear();
            *skip = false;
            *have = false;
        };
    for line in text.split('\n') {
        match line {
            "#data" => {
                flush(&mut data, &mut doc, &mut skip, &mut have);
                have = true;
                section = "data";
            }
            "#errors" | "#new-errors" => section = "errors",
            "#document-fragment" => {
                skip = true;
                section = "fragment";
            }
            "#script-on" => {
                skip = true;
                section = "script";
            }
            "#script-off" => section = "script",
            "#document" => section = "document",
            _ => match section {
                "data" => data.push(line),
                "document" => doc.push(line),
                _ => {}
            },
        }
    }
    flush(&mut data, &mut doc, &mut skip, &mut have);
    cases
}

#[test]
fn tree_construction_conformance() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut passed = 0;
    let mut failed = 0;
    let mut skipped = 0;
    let mut failures = Vec::new();
    for dir in ["conformance", "html5lib"] {
        let Ok(rd) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "dat"))
        {
            let text = std::fs::read_to_string(&path).unwrap();
            for (i, case) in parse_dat(&text).into_iter().enumerate() {
                if case.skip {
                    skipped += 1;
                    continue;
                }
                let got = serialize_html5lib(&parse(&case.data));
                if got == case.expected {
                    passed += 1;
                } else {
                    failed += 1;
                    failures.push(format!(
                        "{}#{i}: {:?}\n--- expected\n{}\n--- got\n{}",
                        path.file_name().unwrap().to_string_lossy(),
                        case.data,
                        case.expected,
                        got
                    ));
                }
            }
        }
    }
    println!("html5lib-format conformance: {passed} passed, {failed} failed, {skipped} skipped");
    for f in failures.iter().take(20) {
        println!("{f}\n");
    }
    assert!(passed >= BASELINE, "passed {passed} < baseline {BASELINE}");
}
