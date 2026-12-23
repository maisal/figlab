//! Run the native binary in a fresh project, with the script outside it.

use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
};

const CLI: &str = env!("CARGO_BIN_EXE_figlab");
const SCRIPT: &str = include_str!("../../../tests/lang/m2/figure.figc");
const CSV: &[u8] = include_bytes!("../../../tests/import/utf8_bom.csv");

struct Example {
    cwd: PathBuf,
    project: PathBuf,
}

impl Example {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let cwd = env::temp_dir().join(format!("figlab-cli-{}-{id}", std::process::id()));
        fs::create_dir(&cwd).unwrap();
        let project = cwd.join("test project");
        fs::create_dir_all(project.join("raw")).unwrap();
        fs::write(project.join("raw/utf8_bom.csv"), CSV).unwrap();
        Self { cwd, project }
    }

    fn invoke(&self) -> Output {
        Command::new(CLI)
            .current_dir(&self.cwd)
            .args(["run", "figure.figc", "--project", "test project"])
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn success(&self) -> String {
        fs::write(self.cwd.join("figure.figc"), SCRIPT).unwrap();
        let output = self.invoke();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
        assert!(!self.cwd.join("fig1.svg").exists());
        assert_eq!(fs::read_dir(&self.project).unwrap().count(), 2);
        fs::read_to_string(self.project.join("fig1.svg")).unwrap()
    }

    fn failure(&self, script: &str, diagnostic: &str) {
        // Even if the failing command left no graph, this independent
        // export would succeed if the runner continued.
        let later = "graph later width=60mm height=45mm\nexport later \"later.svg\"\n";
        fs::write(self.cwd.join("figure.figc"), format!("{script}\n{later}")).unwrap();
        let output = self.invoke();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(error.lines().count(), 1);
        assert!(
            error.starts_with(&format!("figure.figc:{diagnostic}")),
            "{error}"
        );
        assert!(!self.project.join("later.svg").exists());
    }
}

impl Drop for Example {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.cwd).unwrap();
    }
}

#[test]
fn project_procedures_load_before_the_script_and_report_their_own_locations() {
    let example = Example::new();
    let dir = example.project.join("procedures");
    fs::create_dir_all(dir.join("unrelated")).unwrap();
    fs::write(dir.join("other.txt"), "ignored").unwrap();
    fs::write(dir.join("unrelated/bad.figf"), "ignored").unwrap();
    fs::write(
        dir.join("one.figf"),
        "/// Raise a point\nfn raise(x | k) = point(x)+k",
    )
    .unwrap();
    let helper = dir.join("two λ.figf");
    fs::write(&helper, "fn point(a) = a[0]").unwrap();
    fs::write(example.cwd.join("figure.figc"), "raise([3], 4)\nhelp raise").unwrap();
    let output = example.invoke();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.starts_with("7\n")
            && stdout.contains("raise(x | k)")
            && stdout.contains("Raise a point"),
        "{stdout}"
    );
    for (source, diagnostic) in [
        ("fn point(a) = a[2]", "procedures/two λ.figf:1:15: E5001"),
        ("fn point(a) = unknown", "procedures/two λ.figf:1:15: E3012"),
    ] {
        fs::write(&helper, source).unwrap();
        let output = example.invoke();
        assert!(!output.status.success() && output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.starts_with(diagnostic), "{error}");
    }
}

#[cfg(unix)]
#[test]
fn project_procedures_reject_links() {
    let example = Example::new();
    let dir = example.project.join("procedures");
    fs::create_dir(&dir).unwrap();
    let outside = example.cwd.join("other.figf");
    fs::write(&outside, "fn helper(x) = x").unwrap();
    std::os::unix::fs::symlink(outside, dir.join("linked.figf")).unwrap();
    example.failure("1", "1:1: E5007");
}

#[test]
fn version_and_usage() {
    let version = Command::new(CLI).arg("--version").output().unwrap();
    assert!(version.status.success());
    assert_eq!(
        version.stdout,
        format!("figlab {}\n", env!("CARGO_PKG_VERSION")).as_bytes()
    );
    let incomplete = Command::new(CLI)
        .args(["run", "file.figc"])
        .output()
        .unwrap();
    assert_eq!(incomplete.status.code(), Some(2));
    assert!(incomplete.stderr.starts_with(b"usage: figlab"));
}

#[test]
fn repeated_runs_write_the_same_line_and_labels() {
    let example = Example::new();
    let first = example.success();
    assert_eq!(example.success(), first);
    assert!(first.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg""#));
    assert!(first.ends_with("</svg>\n"));
    let mut traces = first
        .lines()
        .filter(|line| line.contains(r#"class="trace""#));
    let trace = traces.next().unwrap();
    assert!(traces.next().is_none());
    assert!(trace.contains(r#"stroke-width="1" d="M"#));
    assert_eq!(trace.matches(" L").count(), 19);
    for label in ["time", "signal"] {
        assert!(
            first
                .lines()
                .any(|line| line.starts_with("<text ")
                    && line.ends_with(&format!(">{label}</text>")))
        );
    }
}

#[test]
fn startup_errors_name_the_script_or_project() {
    let example = Example::new();
    let missing = |name: &str| {
        let output = example.invoke();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap().trim_end(),
            format!(
                "figure.figc:1:1: E5007: cannot read or write '{name}': {}",
                std::io::ErrorKind::NotFound
            )
        );
    };
    missing("figure.figc");
    fs::write(example.cwd.join("figure.figc"), SCRIPT).unwrap();
    fs::rename(&example.project, example.cwd.join("other")).unwrap();
    missing("test project");
}

#[test]
fn missing_files_and_undefined_names_stop_the_run() {
    for (from, to, error) in [
        (
            "utf8_bom.csv",
            "absent.csv",
            "2:6: E5007: cannot read or write 'absent.csv'",
        ),
        (
            "plot fig1",
            "plot absent",
            "4:6: E3001: undefined name 'absent'",
        ),
        ("signal", "absent", "4:11: E3001: undefined name 'absent'"),
        (
            "export fig1",
            "export absent",
            "5:8: E3001: undefined name 'absent'",
        ),
    ] {
        let example = Example::new();
        example.failure(&SCRIPT.replace(from, to), error);
        assert!(!example.project.join("fig1.svg").exists());
    }
}

#[test]
fn failed_export_keeps_the_earlier_output() {
    let example = Example::new();
    // A directory blocks the write even when the test runs as root.
    let blocked = example.project.join("blocked.svg");
    fs::create_dir(&blocked).unwrap();
    example.failure(
        &format!("{SCRIPT}export fig1 \"blocked.svg\"\n"),
        "6:13: E5007: cannot read or write 'blocked.svg'",
    );
    assert!(blocked.is_dir());
    assert!(example.project.join("fig1.svg").is_file());
    assert_eq!(fs::read_dir(&example.project).unwrap().count(), 3);
}

#[test]
fn replacing_an_export_does_not_overwrite_another_link() {
    let example = Example::new();
    let outside = example.cwd.join("previous.svg");
    fs::write(&outside, "previous").unwrap();
    fs::hard_link(&outside, example.project.join("fig1.svg")).unwrap();
    assert!(example.success().starts_with("<svg"));
    assert_eq!(fs::read_to_string(outside).unwrap(), "previous");
}

#[test]
fn parent_paths_cannot_leave_the_project() {
    let example = Example::new();
    example.failure(
        &SCRIPT.replace("fig1.svg", "../outside.svg"),
        "5:1: E5011: this build cannot run export",
    );
    assert!(!example.cwd.join("outside.svg").exists());
}

#[cfg(unix)]
#[test]
fn source_csv_and_svg_links_are_refused() {
    use std::os::unix::fs::symlink;
    for (name, diagnostic) in [
        ("raw", "1:8: E5007: cannot read or write 'raw'"),
        (
            "raw/utf8_bom.csv",
            "2:6: E5007: cannot read or write 'utf8_bom.csv'",
        ),
        ("fig1.svg", "5:13: E5007: cannot read or write 'fig1.svg'"),
    ] {
        let example = Example::new();
        let inside = example.project.join(name);
        let outside = example.cwd.join("other");
        if inside.exists() {
            fs::rename(&inside, &outside).unwrap();
        } else {
            fs::write(&outside, "previous").unwrap();
        }
        symlink(&outside, &inside).unwrap();
        example.failure(SCRIPT, diagnostic);
        assert!(inside.is_symlink());
        if name == "fig1.svg" {
            assert_eq!(fs::read_to_string(outside).unwrap(), "previous");
        }
    }
}

#[cfg(unix)]
#[test]
fn read_only_exports_are_preserved() {
    use std::os::unix::fs::PermissionsExt;
    let example = Example::new();
    let target = example.project.join("fig1.svg");
    fs::write(&target, "previous").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o444)).unwrap();
    example.failure(SCRIPT, "5:13: E5007: cannot read or write 'fig1.svg'");
    assert_eq!(fs::read_to_string(target).unwrap(), "previous");
}

#[test]
fn selection_failure_leaves_the_existing_svg_untouched() {
    let example = Example::new();
    let first = example.success();
    fs::write(
        example.project.join("raw/utf8_bom.csv"),
        "time,signal\n2,10\n1,11\n",
    )
    .unwrap();
    example.failure(
        SCRIPT,
        "5:13: E5007: cannot read or write 'fig1.svg': the x array is not in ascending order",
    );
    assert_eq!(
        fs::read_to_string(example.project.join("fig1.svg")).unwrap(),
        first
    );
}

#[cfg(unix)]
#[test]
fn exports_are_private_even_when_replacing_a_public_file() {
    use std::os::unix::fs::PermissionsExt;
    let example = Example::new();
    let target = example.project.join("fig1.svg");
    example.success();
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o077,
        0
    );
    fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
    example.success();
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o077,
        0
    );
}

#[test]
fn replacing_one_column_can_invalidate_an_existing_trace() {
    let example = Example::new();
    let target = example.project.join("fig1.svg");
    fs::write(&target, "previous").unwrap();
    fs::write(example.project.join("raw/short.csv"), "time\n1\n").unwrap();
    example.failure(
        &SCRIPT.replace(
            "export fig1",
            "load \"short.csv\" from=raw replace=true\nexport fig1",
        ),
        "6:8: E5003:",
    );
    assert_eq!(fs::read_to_string(target).unwrap(), "previous");
}

#[test]
fn help_matches_standalone_output_without_scanning_the_project() {
    let example = Example::new();
    fs::write(
        example.project.join("private.figf"),
        "/// Private text\nfn private(x) = x",
    )
    .unwrap();
    fs::write(
        example.cwd.join("figure.figc"),
        "help\nhelp gauss\nhelp private\nhelp fit",
    )
    .unwrap();
    let output = example.invoke();
    assert_eq!(output.status.code(), Some(1));
    let index = Command::new(CLI).arg("help").output().unwrap();
    let gauss = Command::new(CLI).args(["help", "gauss"]).output().unwrap();
    assert_eq!(output.stdout, [index.stdout, gauss.stdout].concat());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.starts_with("figure.figc:3:6: E3001: unknown help topic 'private'"));
}

#[test]
fn expression_log_stops_at_the_first_error() {
    let example = Example::new();
    let script = r#"let name = "a""b"
name + "!"
array a = [1, -0, nan, inf]
a
a[0] * 2
a[4]
99"#;
    fs::write(example.cwd.join("figure.figc"), script).unwrap();
    let output = example.invoke();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"\"a\"\"b!\"\n[1, -0, nan, inf]\n2\n");
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .starts_with("figure.figc:6:1: E5001:")
    );
}

#[test]
fn wildcard_import_uses_regular_files_in_the_named_source() {
    let example = Example::new();
    let folder = example.project.join("raw");
    fs::write(folder.join("grid2.csv"), b"x,y\n3,4\n").unwrap();
    fs::write(folder.join("grid1.csv"), b"x,y\n1,2\n").unwrap();
    fs::create_dir(folder.join("grid3.csv")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(folder.join("missing"), folder.join("grid4.csv")).unwrap();
    fs::write(
        example.cwd.join("figure.figc"),
        concat!(
            "source raw\n",
            "load \"grid*.csv\" from=raw into=root.measurements\n",
            "root.measurements.grid1.y[0] + root.measurements.grid2.x[0]\n",
        ),
    )
    .unwrap();
    let result = example.invoke();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), "5");
}

#[test]
fn restoring_the_full_view_recovers_the_original_svg() {
    let example = Example::new();
    fs::write(
        example.cwd.join("figure.figc"),
        include_bytes!("../../../tests/lang/graphs/view.figc"),
    )
    .unwrap();
    let output = example.invoke();
    assert!(output.status.success(), "{output:?}");
    let svg = |file: &str| fs::read_to_string(example.project.join(file)).unwrap();
    let both = svg("both.svg");
    assert_eq!(both, svg("reset.svg"));
    assert!(both.contains(r##"stroke="#1f77b4""##));
    for file in ["single.svg", "removed.svg"] {
        let one = svg(file);
        assert!(!one.contains("#1f77b4"));
        assert_eq!(one.matches(r#"class="trace""#).count(), 1);
    }
}

#[test]
fn both_time_labels_use_the_same_five_rows_from_the_full_column_origin() {
    let example = Example::new();
    fs::write(
        example.project.join("raw/times.csv"),
        include_bytes!("../../../tests/lang/graphs/inputs/raw/times.csv"),
    )
    .unwrap();
    fs::write(
        example.cwd.join("figure.figc"),
        include_bytes!("../../../tests/lang/graphs/time.figc"),
    )
    .unwrap();
    let output = example.invoke();
    assert!(output.status.success(), "{output:?}");
    for (file, label) in [
        ("calendar.svg", "time (2025-01-02)"),
        ("elapsed.svg", "time (elapsed s)"),
    ] {
        let svg = fs::read_to_string(example.project.join(file)).unwrap();
        assert!(svg.contains(&format!(">{label}</text>")));
        let trace = svg
            .lines()
            .find(|line| line.contains(r#"class="trace""#))
            .unwrap();
        assert_eq!(trace.matches(" L").count(), 4);
    }
}

#[test]
fn a_stale_origin_or_numeric_replacement_cannot_overwrite_a_calendar_export() {
    let example = Example::new();
    fs::write(
        example.project.join("raw/times.csv"),
        include_bytes!("../../../tests/lang/graphs/inputs/raw/times.csv"),
    )
    .unwrap();
    let source = include_str!("../../../tests/lang/graphs/time.figc");
    let (setup, _) = source.split_once("axis fig1 both").unwrap();
    let output = example.project.join("calendar.svg");
    fs::write(&output, "previous").unwrap();
    for change in [
        "root.scan1.time[1] = 1735775998",
        "root.scan1.time[1] = 1735775999.5",
        "array root.scan1.time = [0,1,2,3,4,5,6]",
    ] {
        example.failure(
            &format!("{setup}{change}\nexport fig1 \"calendar.svg\""),
            "7:8: E4005:",
        );
        assert_eq!(fs::read_to_string(&output).unwrap(), "previous");
    }
}
