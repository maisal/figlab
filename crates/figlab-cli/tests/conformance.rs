//! Check the conformance corpus and the failures reported by `figlab test`.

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
fn compares_every_log_result_and_rejects_invalid_expectations() {
    let suite = Suite::new();
    suite.write("log.figc", "1\n2\n");
    for (log, result) in [
        ("[]", 1),
        (r#"["1"]"#, 2),
        (r#"["1","20"]"#, 2),
        (r#"["2","1"]"#, 1),
        (r#"["1","2","3"]"#, 3),
    ] {
        suite.write(
            "log.expected.json",
            &format!(r#"{{"doc":"Log","mode":"run","errors":[],"outputs":[],"log":{log}}}"#),
        );
        let errors = suite.failure();
        assert!(
            errors.contains(&format!("expression log differs at result {result}")),
            "{errors}"
        );
    }
    for field in ["null", "[1]"] {
        suite.write(
            "log.expected.json",
            &format!(r#"{{"doc":"Log","mode":"run","errors":[],"outputs":[],"log":{field}}}"#),
        );
        assert!(suite.failure().contains("invalid type"));
    }
    suite.write(
        "log.expected.json",
        r#"{"doc":"Log","mode":"run","errors":[],"outputs":[]}"#,
    );
    assert_eq!(run(&suite.0).stdout, b"1 passed, 0 failed\n");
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
fn malformed_cases_never_pass() {
    let suite = Suite::new();
    for (name, expected) in [
        (
            "check",
            r#"{"doc":"Check","mode":"check","errors":[],"outputs":[]}"#,
        ),
        (
            "run",
            r#"{"doc":"Missing outputs","mode":"run","errors":[]}"#,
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
    assert!(errors.contains("check.expected.json: unknown field `outputs`"));
    assert!(errors.contains("run.expected.json: missing field `outputs`"));
    assert!(errors.contains("0 passed, 7 failed"), "{errors}");
}

#[test]
fn check_catches_incorrect_positions_and_does_not_access_inputs() {
    let suite = Suite::new();
    suite.write("inputs", "Reading a fixture map here would fail.");
    suite.write("sample.figc", "plot g y label=\"🚀\" style=bad\n");
    suite.write(
        "sample.expected.json",
        r#"{"doc":"Wrong position","mode":"check","errors":[{"code":"E4005","line":1,"column":27}]}"#,
    );
    let failure = suite.failure();
    assert!(failure.contains("sample.figc: diagnostic 1:"), "{failure}");
    assert!(failure.contains(r#""column":26"#), "{failure}");
}

#[test]
fn run_corpus_uses_the_original_csv_bytes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    assert_eq!(
        fs::read(root.join("lang/m2/inputs/raw/utf8_bom.csv")).unwrap(),
        fs::read(root.join("import/utf8_bom.csv")).unwrap(),
    );
    let output = run(&root.join("lang"));
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
}

#[test]
fn isolated_sessions_compare_files_after_the_first_error() {
    let suite = Suite::new();
    let folder = suite.0.join("inputs/raw");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("utf8_bom.csv"), b"x,y\n0,1\n1,2\n").unwrap();
    let script = "source raw\nload \"utf8_bom.csv\" from=raw format=csv header=1\ngraph g width=60mm height=45mm\nplot g y vs x\nexport g \"z.svg\"\nexport g \"a.svg\"\nexport g \"z.svg\"\nsource absent\nexport g \"never.svg\"\n";
    suite.write("first.figc", script);
    suite.write("first.expected.json", r#"{"doc":"Repeated writes","mode":"run","errors":[{"code":"E5007","line":8,"column":8}],"outputs":["z.svg","a.svg"]}"#);
    suite.write(
        "second.figc",
        "load \"utf8_bom.csv\" from=raw format=csv header=1\n",
    );
    suite.write("second.expected.json", r#"{"doc":"Fresh session","mode":"run","errors":[{"code":"E3001","line":1,"column":26}],"outputs":[]}"#);
    suite.write("a.svg", "keep this");
    let output = Command::new(CLI)
        .current_dir(&suite.0)
        .args(["test", "."])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"2 passed, 0 failed\n");
    assert_eq!(fs::read(suite.0.join("a.svg")).unwrap(), b"keep this");
    assert!(!suite.0.join("z.svg").exists());
    assert!(!suite.0.join("never.svg").exists());
}

#[test]
fn fixture_names_are_data_and_help_keeps_the_report_clean() {
    let suite = Suite::new();
    fs::create_dir_all(suite.0.join("inputs/raw")).unwrap();
    suite.write("inputs/raw/data.figc", "x,y\n0,1\n");
    suite.write("inputs/raw/other.expected.json", "unrelated");
    suite.write(
        "a.figc",
        "help plot\nsource raw\nload \"data.figc\" from=raw format=csv header=1\n",
    );
    suite.write(
        "a.expected.json",
        r#"{"doc":"Input files","mode":"run","errors":[],"outputs":[]}"#,
    );
    let output = run(&suite.0);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"1 passed, 0 failed\n");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("data.figc", suite.0.join("inputs/raw/link")).unwrap();
        assert!(suite.failure().contains("link: expected a regular file"));
    }
}

#[test]
fn rejects_output_mismatches_and_function_runs() {
    let suite = Suite::new();
    suite.write("extra.figc", "");
    suite.write(
        "extra.expected.json",
        r#"{"doc":"Missing export","mode":"run","errors":[],"outputs":["fig.svg"]}"#,
    );
    suite.write("function.figf", "");
    suite.write(
        "function.expected.json",
        r#"{"doc":"Function","mode":"run","errors":[],"outputs":[]}"#,
    );
    let errors = suite.failure();
    assert!(errors.contains(r#"extra.figc: expected outputs ["fig.svg"], got []"#));
    assert!(errors.contains("function.expected.json: run requires a .figc source"));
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

#[test]
fn checks_surviving_state_after_the_first_error_and_reports_the_sample() {
    let suite = Suite::new();
    fs::create_dir_all(suite.0.join("inputs/raw")).unwrap();
    suite.write("inputs/raw/file.csv", "x,y\n1,2\n3,4\n");
    suite.write(
        "a.figc",
        "source raw\nload \"file.csv\" from=raw format=csv header=1\nsource absent\n",
    );
    let want = r#"{
        "doc":"State after load", "mode":"run", "outputs":[],
        "errors":[{"code":"E5007","line":3,"column":8}],
        "arrays":{
            "root.x":{"type":"float64","shape":[2],"unit":"","coordinates":[null],"values":[1,3]},
            "root.y":{"type":"float64","shape":[2],"unit":"","coordinates":[null],"values":[2,4]}
        },
        "variables":{}
    }"#;
    suite.write("a.expected.json", want);
    let output = run(&suite.0);
    assert!(output.status.success(), "{output:?}");
    suite.write("a.expected.json", &want.replace("[2,4]", "[2,5]"));
    assert!(
        suite
            .failure()
            .contains("root.y: values[1]: expected 5, got 4")
    );
    for invalid in [
        want.replace(r#""variables":{}"#, r#""variables":null"#),
        want.replace(r#""variables":{}"#, r#""variables":[]"#),
        want.replace(r#""root.x":"#,r#""root.x":{"type":"float64","shape":[2],"unit":"","coordinates":[null],"values":[1,3]},"root.x":"#),
        want.replace(r#""unit":"""#, r#""unit":"","extra":true"#),
        want.replace(r#"{"type":"float64","shape":[2],"unit":"","coordinates":[null],"values":[1,3]}"#,r#"["float64",[2],[null],"",[1,3]]"#),
    ] {
        suite.write("a.expected.json", &invalid);
        assert!(suite.failure().contains("0 passed, 1 failed"));
    }
}

#[test]
fn only_run_permits_state_maps_and_null_does_not_disable_checks() {
    let suite = Suite::new();
    for (name, expected) in [
        (
            "parse",
            r#"{"doc":"Parse","mode":"parse","errors":[],"arrays":{}}"#,
        ),
        (
            "null",
            r#"{"doc":"Null","mode":"run","errors":[],"outputs":[],"arrays":null}"#,
        ),
        (
            "unknown",
            r#"{"doc":"Unknown","mode":"run","errors":[],"outputs":[],"array":{}}"#,
        ),
    ] {
        suite.write(&format!("{name}.figc"), "");
        suite.write(&format!("{name}.expected.json"), expected);
    }
    assert!(suite.failure().contains("0 passed, 3 failed"));
}

#[test]
fn schema_integers_accept_decimal_and_exponent_forms_in_both_modes() {
    let suite = Suite::new();
    fs::create_dir_all(suite.0.join("inputs/raw")).unwrap();
    suite.write("inputs/raw/file.csv", "x,y\n1,2\n3,4\n");
    suite.write("parse.figc", "@");
    suite.write(
        "parse.expected.json",
        r#"{"doc":"Parse","mode":"parse","errors":[{"code":"E1003","line":1e0,"column":1.0}]}"#,
    );
    suite.write(
        "run.figc",
        "source raw\nload \"file.csv\" from=raw format=csv header=1\nsource absent\n",
    );
    let want = r#"{
        "doc":"Integral sizes and positions", "mode":"run", "outputs":[],
        "errors":[{"code":"E5007","line":3.0,"column":8e0}],
        "arrays":{
            "root.x":{"type":"float64","shape":[2.0],"unit":"","coordinates":[null],"values":[1,3]},
            "root.y":{"type":"float64","shape":[2e0],"unit":"","coordinates":[null],"values":[2,4]}
        }
    }"#;
    suite.write("run.expected.json", want);
    let output = run(&suite.0);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"2 passed, 0 failed\n");
    for invalid in ["2.5", "-1", "18446744073709551616", "null", r#""2""#] {
        suite.write(
            "run.expected.json",
            &want.replace("[2.0]", &format!("[{invalid}]")),
        );
        assert!(suite.failure().contains("nonnegative integer dimension"));
    }
    for invalid in ["3.5", "0", "-1", "18446744073709551616", "null", r#""3""#] {
        suite.write("run.expected.json", &want.replace("3.0", invalid));
        assert!(suite.failure().contains("positive integer for line"));
    }
    suite.write("run.expected.json", &want.replace("8e0", "null"));
    assert!(suite.failure().contains("positive integer for column"));
    suite.write(
        "run.expected.json",
        &want.replace("8e0", r#"8e0,"extra":true"#),
    );
    assert!(suite.failure().contains(r#""extra":true"#));
}
