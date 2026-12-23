//! Project functions have one checked set of files, shared by execution and help.

use super::{LIMIT, RunError, Session, procedure_memory};
use figlab_io::project::validate_procedure_names;
use figlab_lang::{
    checker::CommandError,
    functions::check_functions,
    help::Catalog,
    lexer::Position,
    parser::{ExprId, FileKind, Parsed, StatementKind, parse},
};
use std::{collections::BTreeMap, fmt, sync::Arc};

/// Errors for a rejected replacement, in file and source order.
#[derive(Debug)]
pub struct FunctionErrors(pub BTreeMap<String, Vec<CommandError>>);

impl fmt::Display for FunctionErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for (name, errors) in &self.0 {
            for error in errors {
                if !first {
                    writeln!(f)?;
                }
                first = false;
                write!(
                    f,
                    "procedures/{}:{}:{}: {}: {}",
                    name.escape_debug(),
                    error.at.line,
                    error.at.column,
                    error.code,
                    error.message
                )?;
            }
        }
        Ok(())
    }
}

impl std::error::Error for FunctionErrors {}

impl FunctionErrors {
    fn file(name: &str, message: impl ToString) -> Self {
        let error = CommandError {
            at: Position { line: 1, column: 1 },
            code: "E5007",
            message: message.to_string(),
        };
        Self([(name.to_owned(), vec![error])].into())
    }
}

pub(super) type Sources = BTreeMap<String, Vec<u8>>;

// Keep the checked estimate with its immutable source files. It also
// reserves room for the next script to parse the saved definitions.
#[derive(Debug, Default)]
pub(super) struct Snapshot {
    files: Sources,
    memory: usize,
}

fn parse_files(files: &Sources) -> Vec<Parsed<'_>> {
    files
        .values()
        .map(|bytes| parse(FileKind::Function, bytes))
        .collect()
}

impl Session {
    /// Resume a checked folder snapshot without replaying its history.
    /// The host owns the graphs and resolves the registered source names.
    pub fn from_project(
        project: figlab_io::project::Project,
    ) -> Result<(Self, figlab_graph::Model), FunctionErrors> {
        let mut session = Self {
            store: project.store,
            sources: project.sources,
            ..Self::default()
        };
        session.replace_functions(project.procedures)?;
        Ok((session, project.graphs))
    }

    /// Space left for the sum of [procedure_memory] estimates while the last
    /// accepted set is live. Hosts check this before allocating file buffers.
    pub fn procedure_budget(&self) -> usize {
        LIMIT
            .saturating_sub(self.reserved)
            .saturating_sub(self.store.value_bytes())
            .saturating_sub(self.functions.memory)
    }

    /// Install a complete snapshot of procedures/*.figf after a save or project
    /// switch. Keys are file names relative to procedures/. The host owns paths.
    /// An empty snapshot clears the functions. Failure keeps the last valid set.
    pub fn replace_functions(&mut self, files: Sources) -> Result<(), FunctionErrors> {
        self.replace_with_budget(files, self.procedure_budget())
    }

    fn replace_with_budget(&mut self, files: Sources, budget: usize) -> Result<(), FunctionErrors> {
        let mut memory = 0usize;
        for (name, bytes) in &files {
            memory = procedure_memory(bytes.len())
                .and_then(|cost| memory.checked_add(cost))
                .filter(|&total| total <= budget)
                .ok_or_else(|| {
                    FunctionErrors::file(name, "procedure files exceed the memory budget")
                })?;
        }
        validate_procedure_names(files.keys().map(String::as_str))
            .map_err(|e| FunctionErrors::file("", e))?;
        let catalog = check_functions(&parse_files(&files)).map_err(|errors| {
            FunctionErrors(
                files
                    .keys()
                    .cloned()
                    .zip(errors)
                    .filter(|(_, e)| !e.is_empty())
                    .collect(),
            )
        })?;
        self.functions = Arc::new(Snapshot { files, memory });
        self.help = catalog;
        Ok(())
    }

    /// Signatures and adjacent documentation for the editor and the help command.
    pub fn help(&self) -> &Catalog {
        &self.help
    }
}

pub(super) struct Definition<'a> {
    pub file: usize,
    pub filename: &'a str,
    pub slots: BTreeMap<&'a str, usize>,
    pub is_model: bool,
    pub body: ExprId,
}

// The AST borrows its source. Parse the checked snapshot once per script,
// regardless of how many times the script calls each function.
#[derive(Default)]
pub(super) struct Functions<'a> {
    pub files: Vec<Parsed<'a>>,
    pub names: BTreeMap<&'a str, Definition<'a>>,
    pub bytes: usize,
}

impl<'a> Functions<'a> {
    pub fn new(snapshot: &'a Snapshot, budget: usize) -> Result<Self, RunError> {
        // A host may have loaded more data since it saved the functions.
        if snapshot.memory > budget {
            return Err(RunError::new(
                "E5011",
                Position { line: 1, column: 1 },
                "this build cannot parse the saved functions within its memory budget",
            ));
        }
        let sources = &snapshot.files;
        let files = parse_files(sources);
        let mut names = BTreeMap::new();
        for (file, (filename, parsed)) in sources.keys().zip(&files).enumerate() {
            for statement in &parsed.statements {
                let StatementKind::Function {
                    name,
                    inputs,
                    parameters,
                    body,
                    ..
                } = &statement.kind
                else {
                    unreachable!("checked function file")
                };
                let slots = inputs
                    .iter()
                    .chain(parameters)
                    .enumerate()
                    .map(|(i, t)| (t.text, i))
                    .collect();
                names.insert(
                    name.text,
                    Definition {
                        file,
                        filename,
                        slots,
                        is_model: inputs.len() == 1 && !parameters.is_empty(),
                        body: *body,
                    },
                );
            }
        }
        Ok(Self {
            files,
            names,
            bytes: snapshot.memory,
        })
    }
}

#[test]
fn old_files_and_live_data_stay_charged_until_a_save_succeeds() {
    use figlab_core::store::{OnConflict, Variable};
    let mut session = Session::default();
    session
        .store_mut()
        .insert_variable("memo", Variable::Text("stored".into()), OnConflict::Reject)
        .unwrap();
    let original = b"fn old(x) = x";
    session
        .replace_functions([("old.figf".into(), original.to_vec())].into())
        .unwrap();
    let active = procedure_memory(original.len()).unwrap();
    assert_eq!(session.procedure_budget(), LIMIT - 6 - active);
    let first = b"fn fresh(x) = x+1";
    let second = b"fn last(x) = x+2";
    let total = procedure_memory(first.len()).unwrap() + procedure_memory(second.len()).unwrap();
    let save = || {
        [
            ("a.figf".into(), first.to_vec()),
            ("b.figf".into(), second.to_vec()),
        ]
        .into()
    };
    let errors = session.replace_with_budget(save(), total - 1).unwrap_err();
    assert_eq!(errors.0["b.figf"][0].code, "E5007");
    assert!(session.help().lookup("old").is_some());
    assert!(matches!(
        Functions::new(&session.functions, active - 1),
        Err(RunError { code: "E5011", .. })
    ));
    assert!(
        Functions::new(&session.functions, active)
            .unwrap()
            .names
            .contains_key("old")
    );
    assert_eq!(session.procedure_budget(), LIMIT - 6 - active);
    session.replace_with_budget(save(), total).unwrap();
    assert_eq!(session.procedure_budget(), LIMIT - 6 - total);
    assert_eq!(
        Functions::new(&session.functions, total).unwrap().bytes,
        total
    );
    assert!(session.help().lookup("old").is_none());
}
