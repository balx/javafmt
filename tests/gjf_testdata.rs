//! google-java-format's own formatter testdata, run through javafmt.
//!
//! - `tests/testdata` and `tests/testjavadoc` hold a vendored subset (always run).
//! - The full set runs too when a google-java-format v2.0.0 checkout is available at `$GJF_SRC`
//!   or `~/.cache/javafmt/gjf`; otherwise that part is skipped with a message.
//!
//! Modes match gjf's tests: testdata uses FormatterIntegrationTest's settings (cleanups off,
//! imports untouched, modifiers reordered, long strings reflowed); testjavadoc uses
//! `new Formatter().formatSource` (cleanups on, imports and strings untouched).

use javafmt::Options;
use std::path::{Path, PathBuf};

fn testdata_options() -> Options {
    Options {
        cleanup: false,
        sort_imports: false,
        remove_unused_imports: false,
        ..Default::default()
    }
}

fn javadoc_options() -> Options {
    Options {
        sort_imports: false,
        remove_unused_imports: false,
        reflow_long_strings: false,
        ..Default::default()
    }
}

/// Formats every `*.input` in `dir`, compares with `*.output`, and checks idempotence.
/// Returns (cases, failures).
fn run_dir(dir: &Path, options: &Options) -> (usize, Vec<String>) {
    let mut inputs: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "input"))
        .collect();
    inputs.sort();
    let mut failures = Vec::new();
    for input_path in &inputs {
        let input = std::fs::read_to_string(input_path).unwrap();
        let expected = std::fs::read_to_string(input_path.with_extension("output")).unwrap();
        let name = input_path
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        match javafmt::format(&input, options) {
            Ok(out) if out == expected => match javafmt::format(&out, options) {
                Ok(again) if again == out => {}
                _ => failures.push(format!("{name}: not idempotent")),
            },
            Ok(_) => failures.push(format!("{name}: output differs")),
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    (inputs.len(), failures)
}

fn check(label: &str, dir: &Path, options: &Options) {
    let (n, failures) = run_dir(dir, options);
    eprintln!("{label}: {} of {n} passed", n - failures.len());
    assert!(n > 0, "{label}: no cases found in {}", dir.display());
    assert!(
        failures.is_empty(),
        "{label} failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn vendored_testdata() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/testdata");
    check("vendored testdata", &dir, &testdata_options());
}

#[test]
fn vendored_testjavadoc() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/testjavadoc");
    check("vendored testjavadoc", &dir, &javadoc_options());
}

fn gjf_resources() -> Option<PathBuf> {
    let root = std::env::var_os("GJF_SRC").map(PathBuf::from).or_else(|| {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/javafmt/gjf"))
    })?;
    let dir = root.join("core/src/test/resources/com/google/googlejavaformat/java");
    dir.is_dir().then_some(dir)
}

#[test]
fn full_gjf_testdata() {
    let Some(res) = gjf_resources() else {
        eprintln!(
            "SKIPPED full_gjf_testdata: no google-java-format v2.0.0 checkout at $GJF_SRC or \
             ~/.cache/javafmt/gjf (git clone --depth 1 --branch v2.0.0 \
             https://github.com/google/google-java-format)"
        );
        return;
    };
    check("gjf testdata", &res.join("testdata"), &testdata_options());
    check(
        "gjf testjavadoc",
        &res.join("testjavadoc"),
        &javadoc_options(),
    );
}
