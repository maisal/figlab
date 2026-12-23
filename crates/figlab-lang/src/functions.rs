//! Check the names and calls in pure function definitions (language.md 6–8).

use crate::{
    checker::{
        CommandError,
        semantic::{self, Project},
    },
    error_summary,
    help::{BUILTINS, Catalog, check_function_name},
    lexer::{Diagnostic, Position},
    parser::{ExprId, ExprKind, Parsed, StatementKind},
};
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

/// Estimated storage for one saved procedure, including the peak cost of
/// parsing and checking it. Dense expressions can need a token and a tree
/// node per source byte. Include fixed space even for an empty file.
/// A caller must reject overflow and check the sum before reading the files.
pub fn procedure_memory(source_bytes: usize) -> Option<usize> {
    source_bytes.checked_mul(512)?.checked_add(4096)
}

#[test]
fn procedure_memory_covers_dense_expressions_and_checks_both_operations() {
    assert_eq!(procedure_memory(0), Some(4096));
    assert_eq!(procedure_memory(65_547), Some(65_547 * 512 + 4096));
    assert_eq!(procedure_memory(usize::MAX / 512), None);
    assert_eq!(procedure_memory(usize::MAX), None);
}

/// An argument in the built-in function table.
pub struct Parameter {
    /// Spelling in the signature.
    pub name: &'static str,
    /// The value type in commands.json.
    pub kind: &'static str,
    /// Must be supplied by name.
    pub named: bool,
    /// May be omitted.
    pub optional: bool,
    /// Numeric default, if any.
    pub default: Option<f64>,
    /// Allowed numbers of dimensions. An empty slice allows any rank.
    pub dims: &'static [usize],
}

/// Look up the arguments of a built-in function, excluding commands and models.
pub fn builtin_parameters(name: &str) -> Option<&'static [Parameter]> {
    include!(concat!(env!("OUT_DIR"), "/functions.rs"))
}

/// Check all the project's parsed function files together. Forward calls can
/// cross files. Only a successful check returns a replacement help catalog.
/// On failure each file has its own list of errors in source order, including
/// its parser diagnostics. The lists follow the order of `files`.
pub fn check_functions(files: &[Parsed<'_>]) -> Result<Catalog, Vec<Vec<CommandError>>> {
    let (catalog, errors) = check(files, Scope::Project);
    if errors.iter().all(Vec::is_empty) {
        Ok(catalog)
    } else {
        Err(errors)
    }
}

// An editor snapshot can refer to functions defined in other documents.
pub(crate) fn check_document(file: &Parsed<'_>, project: Option<&Project>) -> Vec<CommandError> {
    check(std::slice::from_ref(file), Scope::Document(project))
        .1
        .pop()
        .unwrap()
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Document(Option<&'a Project>),
    Project,
}

struct Definition<'a> {
    file: usize,
    name: &'a str,
    args: BTreeSet<&'a str>,
    arity: usize,
    body: ExprId,
    calls: Vec<(usize, Position)>,
}

fn diagnostic(error: Diagnostic) -> CommandError {
    CommandError::new(error.code, error.at, error_summary(error.code))
}

fn check(files: &[Parsed<'_>], scope: Scope<'_>) -> (Catalog, Vec<Vec<CommandError>>) {
    let mut errors = Vec::new();
    let mut definitions = Vec::new();
    let mut names = BTreeMap::new();
    let mut catalog = Catalog::default();

    for (file, parsed) in files.iter().enumerate() {
        let mut issues: Vec<_> = parsed.errors.iter().copied().map(diagnostic).collect();
        for statement in &parsed.statements {
            let header = catalog.add_definition(statement, |name| {
                if let Entry::Vacant(slot) = names.entry(name) {
                    slot.insert(definitions.len());
                    true
                } else {
                    false
                }
            });
            issues.extend(header.into_iter().map(diagnostic));
            let StatementKind::Function {
                name,
                inputs,
                parameters,
                body,
                ..
            } = &statement.kind
            else {
                continue;
            };
            // Keep checking the body after an error in the signature or docs.
            definitions.push(Definition {
                file,
                name: name.text,
                args: inputs.iter().chain(parameters).map(|t| t.text).collect(),
                arity: inputs.len() + parameters.len(),
                body: *body,
                calls: Vec::new(),
            });
        }
        errors.push(issues);
    }

    for index in 0..definitions.len() {
        let def = &definitions[index];
        let issues = &mut errors[def.file];
        let mut calls = Vec::new();
        walk(&files[def.file], def.body, |expr| match expr {
            ExprKind::Ref(path) => {
                if path.len() != 1 || !def.args.contains(path[0].text) {
                    issues.push(CommandError::new(
                        "E3012",
                        path[0].start,
                        format!(
                            "'{}' is outside the inputs and parameters of '{}'",
                            path.iter()
                                .map(|token| token.text)
                                .collect::<Vec<_>>()
                                .join("."),
                            def.name
                        ),
                    ));
                }
            }
            ExprKind::Call { name, args, named } => {
                if BUILTINS
                    .iter()
                    .any(|e| e.name == name.text && e.kind == "function")
                {
                    return;
                }
                if let Some(&target) = names.get(name.text) {
                    calls.push((target, name.start));
                    let arity = definitions[target].arity;
                    if args.len() != arity || !named.is_empty() {
                        issues.push(CommandError::new(
                            "E4010",
                            name.start,
                            format!(
                                "wrong arguments for '{}' (expected {arity} positional)",
                                name.text
                            ),
                        ));
                    }
                } else if let Scope::Document(Some(project)) = scope
                    && let Some(sig) = project.functions.get(name.text)
                {
                    if args.len() != sig.inputs + sig.parameters.len() || !named.is_empty() {
                        issues.push(CommandError::new(
                            "E4010",
                            name.start,
                            error_summary("E4010"),
                        ));
                    }
                } else if !matches!(scope, Scope::Document(None))
                    || check_function_name(*name).is_err()
                {
                    issues.push(CommandError::new(
                        "E3001",
                        name.start,
                        format!("undefined function '{}'", name.text),
                    ));
                }
            }
            _ => {}
        });
        semantic::check_body(&files[def.file], def.body, issues);
        definitions[index].calls = calls;
    }
    check_cycles(&definitions, &mut errors);
    for list in &mut errors {
        list.sort_by_key(|e| e.at);
    }
    (catalog, errors)
}

// Walk the retained body alone. The expression arena can also contain parts
// of malformed statements and chains too long for the native or wasm stack.
fn walk<'a>(file: &Parsed<'a>, body: ExprId, mut visit: impl FnMut(&ExprKind<'a>)) {
    let mut stack = vec![body];
    while let Some(id) = stack.pop() {
        let expr = &file[id].kind;
        visit(expr);
        match expr {
            ExprKind::Literal(_) | ExprKind::Ref(_) | ExprKind::Parent => {}
            ExprKind::Group(id) | ExprKind::Unary { value: id, .. } => stack.push(*id),
            ExprKind::Binary { left, right, .. } => stack.extend([*right, *left]),
            ExprKind::Conditional {
                condition,
                then_value,
                else_value,
            } => stack.extend([*else_value, *then_value, *condition]),
            ExprKind::Call { args, named, .. } => {
                stack.extend(named.iter().rev().map(|a| a.value));
                stack.extend(args.iter().rev());
            }
            ExprKind::Index { base, selections } => {
                stack.extend(selections.iter().rev().map(|s| s.value));
                stack.push(*base);
            }
            ExprKind::Range { first, last } => {
                stack.extend(last);
                stack.extend(first);
            }
            ExprKind::Array(ids) | ExprKind::List(ids) => stack.extend(ids.iter().rev()),
            ExprKind::Record(fields) => stack.extend(fields.iter().rev().map(|f| f.value)),
        }
    }
}

// A call closes a cycle only if its target is still on the current path.
// Reusing an already checked function from a second caller is valid.
fn check_cycles(defs: &[Definition<'_>], errors: &mut [Vec<CommandError>]) {
    #[derive(Clone, Copy)]
    enum State {
        New,
        Active,
        Done,
    }
    let mut states = vec![State::New; defs.len()];
    let mut stack = Vec::new();
    for root in 0..defs.len() {
        if !matches!(states[root], State::New) {
            continue;
        }
        states[root] = State::Active;
        stack.push((root, defs[root].calls.iter()));
        while let Some((caller, calls)) = stack.last_mut() {
            let Some(&(target, at)) = calls.next() else {
                states[*caller] = State::Done;
                stack.pop();
                continue;
            };
            match states[target] {
                State::Done => {}
                State::New => {
                    states[target] = State::Active;
                    stack.push((target, defs[target].calls.iter()));
                }
                State::Active => errors[defs[*caller].file].push(CommandError {
                    code: "E3011",
                    at,
                    message: format!(
                        "calling '{}' from '{}' closes a cycle",
                        defs[target].name, defs[*caller].name
                    ),
                }),
            }
        }
    }
}
