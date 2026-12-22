//! Format source files without running them.

use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Example(PathBuf);

impl Example {
    fn new(name: &str, source: &[u8]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("figlab-fmt-{}-{id}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, source).unwrap();
        Self(path)
    }

    fn fmt(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_figlab"))
            .current_dir(self.0.parent().unwrap())
            .arg("fmt")
            .arg(self.0.file_name().unwrap())
            .args(args)
            .output()
            .unwrap()
    }

    fn contents(&self) -> Vec<u8> {
        fs::read(&self.0).unwrap()
    }
}

impl Drop for Example {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.parent().unwrap()).unwrap();
    }
}

#[test]
fn check_never_writes_and_format_never_runs() {
    let input = b"load \"missing.csv\" header=1 from=raw\r\n";
    let file = Example::new("my script.figc", input);
    let check = file.fmt(&["--check"]);
    assert_eq!(check.status.code(), Some(1));
    assert!(check.stdout.is_empty());
    assert_eq!(check.stderr, b"my script.figc needs formatting\n");
    assert_eq!(file.contents(), input);
    let fmt = file.fmt(&[]);
    assert!(fmt.status.success(), "{fmt:?}");
    assert!(fmt.stdout.is_empty() && fmt.stderr.is_empty());
    assert_eq!(file.contents(), b"load \"missing.csv\" from=raw header=1\n");
    let check = file.fmt(&["--check"]);
    assert!(check.status.success(), "{check:?}");
    assert!(check.stdout.is_empty() && check.stderr.is_empty());
    assert_eq!(fs::read_dir(file.0.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn function_files_keep_help_text() {
    let file = Example::new("line.figf", b"/// A line\nfn line(x|a,b)=a*x+b");
    assert!(file.fmt(&[]).status.success());
    assert_eq!(
        file.contents(),
        b"/// A line\nfn line(x | a, b) = a * x + b\n"
    );
    assert!(file.fmt(&["--check"]).status.success());
}

#[test]
fn invalid_input_keeps_every_byte() {
    for (input, error) in [
        (&b"let a=1\r\nlet x = .5"[..], "bad.figc:2:9: E1005:"),
        (&b"let x=1\n// \xff"[..], "bad.figc:2:4: E1"),
        (&b"let x=1\nfn f(t)=t"[..], "bad.figc:2:1: E2009:"),
    ] {
        let file = Example::new("bad.figc", input);
        for args in [&[][..], &["--check"]] {
            let output = file.fmt(args);
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stderr.starts_with(error.as_bytes()), "{output:?}");
            assert_eq!(file.contents(), input);
        }
    }
}

#[test]
fn missing_source_uses_the_same_error_kind_as_run() {
    let file = Example::new("missing.figc", b"");
    fs::remove_file(&file.0).unwrap();
    let error = file.fmt(&[]);
    assert_eq!(error.status.code(), Some(1));
    let reason = std::io::ErrorKind::NotFound;
    let message =
        format!("missing.figc:1:1: E5007: cannot read or write 'missing.figc': {reason}\n");
    assert_eq!(error.stderr, message.as_bytes());
}

#[test]
fn invalid_command_lines() {
    let other = Example::new("data.csv", b"1");
    assert_eq!(other.fmt(&[]).status.code(), Some(2));
    assert_eq!(other.contents(), b"1");
    let file = Example::new("script.figc", b"let x=1");
    assert_eq!(file.fmt(&["--write"]).status.code(), Some(2));
    assert_eq!(file.contents(), b"let x=1");
}

#[cfg(unix)]
#[test]
fn source_permissions_and_links() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    let file = Example::new("script.figc", b"let x=1");
    fs::set_permissions(&file.0, fs::Permissions::from_mode(0o400)).unwrap();
    assert_eq!(file.fmt(&[]).status.code(), Some(1));
    assert_eq!(file.contents(), b"let x=1");
    fs::set_permissions(&file.0, fs::Permissions::from_mode(0o460)).unwrap();
    // A privileged account may still be able to open the file for writing.
    if fs::File::options().write(true).open(&file.0).is_err() {
        assert_eq!(
            file.fmt(&["--check"]).stderr,
            b"script.figc needs formatting\n"
        );
        assert_eq!(file.fmt(&[]).status.code(), Some(1));
        assert_eq!(file.contents(), b"let x=1");
    }
    fs::set_permissions(&file.0, fs::Permissions::from_mode(0o640)).unwrap();
    assert!(file.fmt(&[]).status.success());
    let metadata = fs::metadata(&file.0).unwrap();
    assert_eq!(metadata.mode() & 0o777, 0o640);
    assert!(file.fmt(&[]).status.success());
    assert_eq!(fs::metadata(&file.0).unwrap().ino(), metadata.ino());

    let target = file.0.with_extension("target");
    fs::rename(&file.0, &target).unwrap();
    fs::write(&target, "let x=2").unwrap();
    symlink(&target, &file.0).unwrap();
    assert_eq!(file.fmt(&[]).status.code(), Some(1));
    assert!(file.0.is_symlink());
    assert_eq!(file.contents(), b"let x=2");
}
