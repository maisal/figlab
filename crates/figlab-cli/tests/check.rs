//! The checker and runner read the same project while keeping the script
//! relative to the caller. Each command starts a new process.

#[path = "../../figlab-io/examples/project_fixture/mod.rs"]
mod project_fixture;

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

const PROJECT: &str = "saved project";
const SCRIPT: &str = "test.figc";

struct Example {
    cwd: PathBuf,
    project: PathBuf,
}

impl Example {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let cwd = env::temp_dir().join(format!("figlab-check-{}-{id}", std::process::id()));
        fs::create_dir(&cwd).unwrap();
        let project = cwd.join(PROJECT);
        fs::create_dir(&project).unwrap();
        Self { cwd, project }
    }

    fn saved() -> Self {
        let this = Self::new();
        // Use the same 19 files as the browser and the wasm codec.
        let files: BTreeMap<String, Vec<u8>> =
            serde_json::from_str(&project_fixture::round_trip()).unwrap();
        for (name, bytes) in files {
            let path = this.project.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        // These files are outside the manifest. Neither should be executed.
        fs::write(this.project.join("procedures/unlisted.figf"), "bad").unwrap();
        fs::write(this.project.join(SCRIPT), "let invalid =").unwrap();
        this
    }

    fn invoke(&self, args: &[&str], status: i32) -> Output {
        let output = Command::new(env!("CARGO_BIN_EXE_figlab"))
            .current_dir(&self.cwd)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{args:?} {output:?}");
        output
    }

    fn command(&self, source: &str) {
        fs::write(self.cwd.join(SCRIPT), source).unwrap();
    }

    fn check(&self, status: i32) -> String {
        let output = self.invoke(&["check", SCRIPT, "--project", PROJECT], status);
        assert!(output.stdout.is_empty());
        String::from_utf8(output.stderr).unwrap()
    }

    fn dry_run(&self, status: i32) -> Output {
        self.invoke(&["run", SCRIPT, "--project", PROJECT, "--dry-run"], status)
    }
}

impl Drop for Example {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.cwd).unwrap();
    }
}

fn snapshot(path: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for item in fs::read_dir(path).unwrap() {
        let path = item.unwrap().path();
        if path.is_dir() {
            files.insert(path.clone(), Vec::new());
            files.extend(snapshot(&path));
        } else {
            files.insert(path.clone(), fs::read(path).unwrap());
        }
    }
    files
}

#[test]
fn check_reports_all_diagnostics_in_physical_order_without_execution() {
    let example = Example::new();
    example.command("\u{feff}load \"λ📈.csv\" header=3\r\nlet x = zeros(4)\nmissing\nlet y = \n");
    let errors = example.check(1);
    assert_eq!(
        errors,
        "test.figc:1:1: E4006: 'load' needs the option 'from'\n\
         test.figc:1:22: E4005: invalid value for 'header'\n\
         test.figc:2:9: E4004: type mismatch\n\
         test.figc:3:1: E3001: undefined name\n\
         test.figc:4:8: E2001: unexpected token\n"
    );
    // With no project the same worker defers the unresolved external name.
    let standalone = example.invoke(&["check", SCRIPT], 1);
    assert_eq!(
        String::from_utf8(standalone.stderr).unwrap(),
        errors.replace("test.figc:3:1: E3001: undefined name\n", "")
    );
    fs::write(example.cwd.join(SCRIPT), b"1\r\n// \xce\xbb\xff").unwrap();
    assert!(example.check(1).starts_with("test.figc:2:5: E1004:"));

    example.command(include_str!("../../../tests/lang/m2/figure.figc"));
    assert!(example.check(0).is_empty());
    assert_eq!(fs::read_dir(&example.project).unwrap().count(), 0);
    assert!(
        example
            .dry_run(1)
            .stderr
            .starts_with(b"test.figc:1:8: E5007:")
    );
}

#[test]
fn function_checks_use_project_signatures_and_report_missing_descriptions_as_notes() {
    let example = Example::new();
    let path = example.cwd.join("library.figf");
    fs::write(&path, "/// y: scale\nfn foo(x | y) = plus(x,y)\n").unwrap();
    let standalone = example.invoke(&["check", "library.figf"], 0);
    assert_eq!(
        standalone.stderr,
        b"library.figf:2:8: note: missing description for 'x' in 'foo'\n"
    );
    let args = ["check", "library.figf", "--project", PROJECT];
    assert!(
        example
            .invoke(&args, 1)
            .stderr
            .starts_with(b"library.figf:2:17: E3001:")
    );
    fs::create_dir(example.project.join("procedures")).unwrap();
    let helper = example.project.join("procedures/helpers.figf");
    fs::write(&helper, "fn plus(a,b) = a+b").unwrap();
    assert_eq!(example.invoke(&args, 0).stderr, standalone.stderr);
    fs::write(&helper, "fn plus(a) = a").unwrap();
    assert!(
        example
            .invoke(&args, 1)
            .stderr
            .starts_with(b"library.figf:2:17: E4010:")
    );
    fs::write(&helper, "fn plus(a) = missing").unwrap();
    assert!(
        example
            .invoke(&args, 1)
            .stderr
            .starts_with(b"procedures/helpers.figf:1:14: E3012:")
    );
}

#[test]
fn saved_check_uses_current_folder_rank_registered_sources_and_traces() {
    let example = Example::saved();
    let before = snapshot(&example.project);
    example.command("scale(energy, k)\ngrid[0, 1]\nload \"missing.csv\" from=raw into=root.other\nunplot fig1 t1");
    assert!(example.check(0).is_empty());
    example.command(
        "grid[0]\nload \"missing.csv\" from=other\nunplot fig1 absent\nexport absent \"never.svg\"",
    );
    let errors = example.check(1);
    assert_eq!(errors.lines().count(), 4, "{errors}");
    for prefix in ["1:1: E4009:", "2:25: E3001:", "3:13: E3001:", "4:8: E3001:"] {
        assert!(errors.contains(&format!("test.figc:{prefix}")), "{errors}");
    }
    assert_eq!(snapshot(&example.project), before);
}

#[test]
fn saved_histogram_uses_counts_even_when_there_is_one_sample_per_bin() {
    let example = Example::saved();
    let path = example.project.join("graphs/fig1.json");
    let mut graph: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    graph["axes"]["bars"] = serde_json::json!({"kind":"histogram","bins":3,"width":2.0/3.0});
    graph["axes"]["left"]["label"] = "count".into();
    graph["traces"][0]["y"] = "root.scan.energy".into();
    graph["traces"][0]
        .as_object_mut()
        .unwrap()
        .remove("overlay");
    graph["traces"][0]["style"]["mode"] = "bars".into();
    fs::write(path, serde_json::to_vec(&graph).unwrap()).unwrap();
    example.command("export fig1 \"saved.svg\"\n\
                     graph fig1 width=60mm height=45mm replace=true\n\
                     plot fig1 root.scan.energy as=\"t1\" style=bars barmode=histogram bins=3 color=black\n\
                     export fig1 \"fresh.svg\"\n");
    let before = snapshot(&example.project);
    example.dry_run(0);
    assert_eq!(snapshot(&example.project), before);
    example.invoke(&["run", SCRIPT, "--project", PROJECT], 0);
    let saved = fs::read_to_string(example.project.join("saved.svg")).unwrap();
    assert_eq!(saved.matches("class=\"trace\"").count(), 3);
    assert_eq!(
        saved,
        fs::read_to_string(example.project.join("fresh.svg")).unwrap()
    );
}

#[test]
fn a_dry_run_executes_the_saved_session_but_never_changes_files() {
    let example = Example::saved();
    fs::create_dir(example.project.join("raw")).unwrap();
    fs::write(example.project.join("raw/extra.csv"), "x,y\n1,2\n2,4\n").unwrap();
    let dest = example.project.join("old.svg");
    fs::write(&dest, "previous").unwrap();
    let before = snapshot(&example.project);
    let commands = "load \"extra.csv\" from=raw into=root.extra\n\
                    k = 3\nscale(root.extra.y[1], k)\n\
                    export fig1 \"old.svg\"\nexport fig1 \"next.svg\"\n";
    example.command(commands);
    assert!(example.check(0).is_empty());
    let output = example.dry_run(0);
    assert_eq!(output.stdout, b"12\n");
    assert!(output.stderr.is_empty());
    let reordered = example.invoke(&["run", SCRIPT, "--dry-run", "--project", PROJECT], 0);
    assert_eq!(reordered.stdout, output.stdout);
    assert_eq!(snapshot(&example.project), before);
    example.command(&format!("{commands}missing"));
    let failure = example.dry_run(1);
    assert_eq!(failure.stdout, b"12\n");
    assert!(failure.stderr.starts_with(b"test.figc:6:1: E3001:"));
    assert_eq!(snapshot(&example.project), before);

    example.command(commands);
    let output = example.invoke(&["run", SCRIPT, "--project", PROJECT], 0);
    assert_eq!(output.stdout, b"12\n");
    let svg = fs::read(&dest).unwrap();
    assert!(svg.starts_with(b"<svg"));
    assert_eq!(fs::read(example.project.join("next.svg")).unwrap(), svg);
    let mut expected = before;
    expected.insert(dest, svg.clone());
    expected.insert(example.project.join("next.svg"), svg);
    assert_eq!(snapshot(&example.project), expected);
    assert!(!example.cwd.join("next.svg").exists());
}

#[test]
fn dry_run_checks_destinations_and_uses_the_same_renderer() {
    let example = Example::saved();
    fs::create_dir(example.project.join("blocked.svg")).unwrap();
    example.command("export fig1 \"blocked.svg\"");
    let dry = example.dry_run(1);
    assert!(dry.stderr.starts_with(b"test.figc:1:13: E5007:"));
    assert_eq!(
        example
            .invoke(&["run", SCRIPT, "--project", PROJECT], 1)
            .stderr,
        dry.stderr
    );
    example.command("energy[1] = 5\nexport fig1 \"bad.svg\"");
    let dry = example.dry_run(1);
    assert!(dry.stderr.starts_with(b"test.figc:2:13: E5007:"));
    assert_eq!(
        example
            .invoke(&["run", SCRIPT, "--project", PROJECT], 1)
            .stderr,
        dry.stderr
    );
    assert!(!example.project.join("bad.svg").exists());
}

#[cfg(unix)]
#[test]
fn dry_run_rejects_links_even_for_a_nonexistent_target() {
    use std::os::unix::fs::symlink;
    let example = Example::saved();
    let outside = example.cwd.join("outside.svg");
    symlink(&outside, example.project.join("link.svg")).unwrap();
    example.command("export fig1 \"link.svg\"");
    assert!(
        example
            .dry_run(1)
            .stderr
            .starts_with(b"test.figc:1:13: E5007:")
    );
    assert!(!outside.exists());
}

#[test]
fn invalid_projects_never_fall_back_to_the_empty_root() {
    let example = Example::new();
    example.command("1");
    fs::write(example.project.join("manifest.json"), "{}").unwrap();
    let before = snapshot(&example.project);
    let error = example.check(1);
    assert!(error.starts_with("test.figc:1:1: E5007: cannot read or write 'saved project'"));
    for verb in ["check", "run"] {
        let output = example.invoke(&[verb, SCRIPT, "--project", PROJECT], 1);
        assert_eq!(output.stderr, error.as_bytes());
        assert!(output.stdout.is_empty());
    }
    assert_eq!(snapshot(&example.project), before);
}

#[test]
fn usage_and_missing_files_have_distinct_statuses() {
    let example = Example::new();
    for args in [
        &["check"][..],
        &["check", "file.csv"],
        &["check", SCRIPT, "--dry-run"],
        &["run", SCRIPT, "--dry-run"],
        &["run", "commands", "--project", PROJECT],
        &["run", "functions.figf", "--project", PROJECT, "--dry-run"],
        &["run", "--dry-run", "--project", PROJECT],
        &["run", SCRIPT, "--project", "--dry-run"],
        &["run", SCRIPT, "--project", PROJECT, "--invalid"],
    ] {
        let output = example.invoke(args, 2);
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
    assert!(example.check(1).starts_with("test.figc:1:1: E5007:"));
    example.command("1");
    let output = example.invoke(&["check", SCRIPT, "--project", "missing"], 1);
    assert!(
        output
            .stderr
            .starts_with(b"test.figc:1:1: E5007: cannot read or write 'missing'")
    );
}
