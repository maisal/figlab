//! The standalone CLI reads only the public catalog.

use figlab_lang::help::{BUILTINS, Catalog, Page};
use std::{ffi::OsString, process::ExitCode};

pub fn run(args: &[OsString]) -> ExitCode {
    let (topics, json) = match args {
        [topics @ .., flag] if flag == "--json" => (topics, true),
        _ => (args, false),
    };
    let catalog = Catalog::default();
    let page = match topics {
        [] => Page::Index(&catalog),
        [name]
            if let Some(name) = name.to_str()
                && !name.starts_with('-')
                && !name.is_empty() =>
        {
            let Some(page) = catalog.lookup(name) else {
                eprintln!("E3001: unknown help topic {name:?}. Use `figlab help` to list names.");
                return ExitCode::FAILURE;
            };
            page
        }
        _ => {
            eprintln!("{}", super::USAGE);
            return ExitCode::from(2);
        }
    };
    match page {
        Page::Builtin(entry) if json => println!("{}", entry.json),
        Page::Index(_) if json => {
            let entries = BUILTINS.iter().map(|e| e.json).collect::<Vec<_>>();
            println!("[{}]", entries.join(","));
        }
        _ => print!("{page}"),
    }
    ExitCode::SUCCESS
}
