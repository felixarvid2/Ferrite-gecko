//! Runs html5lib-format `.dat` tree-construction cases through the parser.
//!
//! The upstream html5lib-tests tree-construction files now live in web-platform-tests
//! (`html/syntax/parsing/resources/*.dat`) and are vendored in `tests/html5lib/` (see its
//! README); `tests/conformance/*.dat` holds hand-written cases in the same format. Any
//! upstream `.dat` file dropped into `tests/conformance/` or
//! `tests/html5lib/` is picked up automatically. `#document-fragment` cases are
//! parsed with the context element's local name (a fragment case whose context
//! is an SVG or MathML element is skipped: foreign content is not implemented);
//! cases whose expected tree contains an SVG/MathML element are skipped; and
//! `#script-on` cases are parsed with the scripting flag set.

use lode_html::{
    ParserOptions, parse_fragment_with_options, parse_with_options, serialize_html5lib,
    serialize_html5lib_fragment,
};
use std::path::PathBuf;

/// Non-regression floor: the number of cases that pass today.
const BASELINE: usize = 1577;

struct Case {
    data: String,
    expected: String,
    skip: bool,
    /// The context element of a `#document-fragment` case.
    context: Option<String>,
    /// Whether to parse the case with the scripting flag set (`#script-on`).
    scripting: bool,
}

fn parse_dat(text: &str) -> Vec<Case> {
    let mut cases = Vec::new();
    let mut section = "";
    let mut data: Vec<&str> = Vec::new();
    let mut doc: Vec<&str> = Vec::new();
    let mut skip = false;
    let mut context: Option<String> = None;
    let mut scripting = false;
    let mut have = false;
    let mut flush = |data: &mut Vec<&str>,
                     doc: &mut Vec<&str>,
                     skip: &mut bool,
                     context: &mut Option<String>,
                     scripting: &mut bool,
                     have: &mut bool| {
        if *have {
            while doc.last() == Some(&"") {
                doc.pop();
            }
            let expected = doc.join("\n");
            let foreign_context = context
                .as_deref()
                .and_then(|c| c.split(' ').next())
                .is_some_and(|ns| matches!(ns, "svg" | "math"));
            let skip_case = *skip
                || foreign_context
                || expected.contains("<svg ")
                || expected.contains("<math ");
            cases.push(Case {
                data: data.join("\n"),
                expected,
                skip: skip_case,
                context: context.take(),
                scripting: *scripting,
            });
        }
        data.clear();
        doc.clear();
        *skip = false;
        *context = None;
        *scripting = false;
        *have = false;
    };
    for line in text.split('\n') {
        match line {
            "#data" => {
                flush(
                    &mut data,
                    &mut doc,
                    &mut skip,
                    &mut context,
                    &mut scripting,
                    &mut have,
                );
                have = true;
                section = "data";
            }
            "#errors" | "#new-errors" => section = "errors",
            "#document-fragment" => section = "fragment",
            "#script-on" => {
                scripting = true;
                section = "script";
            }
            "#script-off" => section = "script",
            "#document" => section = "document",
            // Free-text description of the case; not part of the expected tree.
            "#description" => section = "description",
            _ => match section {
                "data" => data.push(line),
                "document" => doc.push(line),
                "fragment" => context = Some(line.to_string()),
                _ => {}
            },
        }
    }
    flush(
        &mut data,
        &mut doc,
        &mut skip,
        &mut context,
        &mut scripting,
        &mut have,
    );
    cases
}

#[test]
fn tree_construction_conformance() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut passed = 0;
    let mut failed = 0;
    let mut skipped = 0;
    let mut failures = Vec::new();
    let mut per_file = Vec::new();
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
            let (p0, f0, s0) = (passed, failed, skipped);
            for (i, case) in parse_dat(&text).into_iter().enumerate() {
                if case.skip {
                    skipped += 1;
                    continue;
                }
                let options = ParserOptions {
                    scripting: case.scripting,
                };
                let got = match &case.context {
                    Some(context) => serialize_html5lib_fragment(
                        &parse_fragment_with_options(context, &case.data, options).document,
                    ),
                    None => serialize_html5lib(&parse_with_options(&case.data, options)),
                };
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
            per_file.push(format!(
                "  {}/{}: {} passed, {} failed, {} skipped",
                dir,
                path.file_name().unwrap().to_string_lossy(),
                passed - p0,
                failed - f0,
                skipped - s0
            ));
        }
    }
    for l in &per_file {
        println!("{l}");
    }
    println!("html5lib-format conformance: {passed} passed, {failed} failed, {skipped} skipped");
    // LODE_CONF_ALL=1 prints every failure (for triage); otherwise the first 20.
    let shown = if std::env::var_os("LODE_CONF_ALL").is_some() {
        usize::MAX
    } else {
        20
    };
    for f in failures.iter().take(shown) {
        println!("{f}\n");
    }
    assert!(passed >= BASELINE, "passed {passed} < baseline {BASELINE}");
}
