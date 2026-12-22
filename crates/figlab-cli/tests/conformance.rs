//! Check the syntax corpus and the failures reported by `figlab test`.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

const CLI: &str = env!("CARGO_BIN_EXE_figlab");
const ACCEPT: &str = r#"{"doc":"Valid","mode":"parse","errors":[]}"#;

fn run(dir: &Path) -> Output {
    Command::new(CLI).arg("test").arg(dir).output().unwrap()
}

struct Suite(PathBuf);

impl Suite {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("figlab-cases-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, data: &str) {
        fs::write(self.0.join(name), data).unwrap();
    }

    fn failure(&self) -> String {
        let output = run(&self.0);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty());
        String::from_utf8(output.stderr).unwrap()
    }
}

impl Drop for Suite {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn byte_exact_syntax_corpus() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lang/syntax");
    let count = ["accept", "reject"]
        .into_iter()
        .flat_map(|dir| fs::read_dir(root.join(dir)).unwrap())
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().ends_with(".expected.json"))
        .count();
    let output = run(&root);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(
        output.stdout,
        format!("{count} passed, 0 failed\n").as_bytes()
    );
}

#[test]
fn reports_the_first_difference_per_case_in_path_order() {
    let suite = Suite::new();
    suite.write("extra.figc", "@");
    suite.write("extra.expected.json", ACCEPT);
    suite.write("ordered.figc", "let s = \"Å∝\" $\nend\n");
    suite.write(
        "ordered.expected.json",
        r#"{
        "doc":"Wrong column in the second diagnostic","mode":"parse","errors":[
            {"code":"E1003","line":1,"column":14},
            {"code":"E1009","line":2,"column":2}
        ]
    }"#,
    );
    suite.write("valid.figf", "fn f(x) = x\n");
    suite.write("valid.expected.json", ACCEPT);
    let errors = suite.failure();
    let lines: Vec<_> = errors.lines().collect();
    assert!(lines[0].contains("extra.figc: diagnostic 1: expected none, got"));
    assert!(lines[0].contains("E1003"));
    assert!(lines[1].contains("ordered.figc: diagnostic 2: expected"));
    assert!(lines[1].contains(r#""column":2"#));
    assert!(lines[1].contains(r#""column":1"#));
    assert_eq!(lines[2], "1 passed, 2 failed");
}

#[test]
fn empty_and_unpaired_suites_fail() {
    let suite = Suite::new();
    suite.write("README.md", "No cases");
    assert!(suite.failure().contains("no conformance cases"));
    suite.write("extra.expected.json", ACCEPT);
    suite.write("missing.figf", "");
    suite.write("both.figc", "");
    suite.write("both.figf", "");
    suite.write("both.expected.json", ACCEPT);
    let errors = suite.failure();
    assert!(errors.contains("extra.expected.json: missing .figc or .figf"));
    assert!(errors.contains("missing.expected.json: missing expected result"));
    assert!(errors.contains("both.expected.json: both .figc and .figf"));
    assert!(errors.contains("0 passed, 3 failed"));
}

#[cfg(unix)]
#[test]
fn rejects_directory_links_without_following_them() {
    let suite = Suite::new();
    suite.write("valid.figc", "");
    suite.write("valid.expected.json", ACCEPT);
    std::os::unix::fs::symlink(".", suite.0.join("loop")).unwrap();
    assert!(
        suite
            .failure()
            .contains("loop: expected a regular file or directory")
    );
}

#[test]
fn unsupported_and_malformed_cases_never_pass() {
    let suite = Suite::new();
    for (name, expected) in [
        ("check", r#"{"doc":"Check","mode":"check","errors":[]}"#),
        (
            "run",
            r#"{"doc":"Run","mode":"run","errors":[],"outputs":[]}"#,
        ),
        ("unknown", r#"{"doc":"Other","mode":"other","errors":[]}"#),
        ("missing", r#"{"doc":"Missing errors","mode":"parse"}"#),
        ("empty", r#"{"doc":"","mode":"parse","errors":[]}"#),
        (
            "extra",
            r#"{"doc":"Extra field","mode":"parse","errors":[],"outputs":[]}"#,
        ),
        ("invalid", "{"),
    ] {
        suite.write(&format!("{name}.figc"), "");
        suite.write(&format!("{name}.expected.json"), expected);
    }
    let errors = suite.failure();
    assert!(errors.contains("check.expected.json: unsupported mode 'check'"));
    assert!(errors.contains("run.expected.json: unsupported mode 'run'"));
    assert!(errors.contains("0 passed, 7 failed"), "{errors}");
}

#[test]
fn requires_one_directory_argument() {
    for args in [vec!["test"], vec!["test", "a", "b"]] {
        let output = Command::new(CLI).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("figlab test <dir>")
        );
    }
}
