//! Standalone help has no project and never reads local function files.

use figlab_lang::help::BUILTINS;
use std::process::{Command, Output};

fn invoke(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_figlab"))
        .arg("help")
        .args(args)
        .output()
        .unwrap()
}

fn success(args: &[&str]) -> String {
    let output = invoke(args);
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn public_index_and_named_pages_have_text_and_json_forms() {
    let index = success(&[]);
    for heading in ["Commands", "Functions", "Fit models"] {
        assert!(index.contains(heading));
    }
    let json = BUILTINS.iter().map(|item| item.json).collect::<Vec<_>>();
    assert_eq!(success(&["--json"]), format!("[{}]\n", json.join(",")));
    for name in ["fit", "ramp", "gauss", "help"] {
        let entry = BUILTINS.iter().find(|e| e.name == name).unwrap();
        assert_eq!(success(&[name, "--json"]), format!("{}\n", entry.json));
        assert_eq!(success(&[name]), entry.text);
    }
    assert!(success(&["ramp"]).contains("step= (number, optional, default 1)"));
    assert!(success(&["graph"]).contains("default \"Arimo\""));
    assert!(success(&["fit"]).contains("maxiter= (integer, optional, default 200, min 1)"));
    assert!(success(&["plot"]).contains("vs x"));
}

#[test]
fn report_unknown_topics_and_usage_on_stderr_only() {
    for args in [&["Gauss", "--json"][..], &["missing"]] {
        let output = invoke(args);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains(args[0]) && error.contains("E3001") && error.contains("figlab help")
        );
    }
    for args in [
        &["fit", "extra"][..],
        &["--json", "--json"],
        &["--other"],
        &[""],
    ] {
        let output = invoke(args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("figlab help [<name>] [--json]")
        );
    }
}
