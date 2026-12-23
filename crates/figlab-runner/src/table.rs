//! A table edit commits as a unit. Ordinary scripts still stop at the first
//! error and keep their earlier statements (language.md 8).
use super::{Host, LIMIT, RunError, eval, functions};
use figlab_core::store::Store;
use figlab_lang::{
    lexer::Position,
    parser::{ExprKind, FileKind, StatementKind, parse},
};
use std::collections::BTreeSet;

/// Evaluate a rectangle against a private copy of the namespace. Return
/// that copy for graph checks before the worker publishes the change.
/// The second result is the space still held by the original snapshot.
pub fn stage_table(
    store: &Store,
    host: &mut impl Host,
    commands: &[u8],
    reserved: usize,
) -> Result<(Store, usize), RunError> {
    let start = Position { line: 1, column: 1 };
    let limit = || RunError::new("E5007", start, "table edit exceeds the memory budget");
    let space = LIMIT.checked_sub(reserved).ok_or_else(limit)?;
    // A compact literal can require many tokens and AST nodes.
    let parse_bytes = commands.len().saturating_mul(128);
    let free = space
        .checked_sub(store.value_bytes())
        .and_then(|n| n.checked_sub(parse_bytes))
        .ok_or_else(limit)?;
    if commands.len() > 8 * 1024 * 1024 {
        return Err(limit());
    }
    let file = parse(FileKind::Command, commands);
    if let Some(&error) = file.errors.first() {
        return Err(error.into());
    }
    let invalid = |at| RunError::new("E4004", at, "expected a table assignment or a new array");
    if file.statements.is_empty() {
        return Err(invalid(start));
    }
    let (mut staged, mut extra) = store.snapshot(free).ok_or_else(limit)?;
    let snapshot = functions::Snapshot::default();
    let functions = functions::Functions::new(&snapshot, free)?;
    let mut written = BTreeSet::new();
    for statement in &file.statements {
        let at = statement.start;
        let mut keep = 0;
        match &statement.kind {
            StatementKind::Define {
                keyword, target, ..
            } if keyword.text == "array" => {
                let name = target.last().expect("the parser checked the definition");
                figlab_io::project::validate_source_names([name.text])
                    .map_err(|e| RunError::new("E5007", name.start, e.to_string()))?;
                if staged.resolve(&eval::path(target)).is_ok() {
                    return Err(RunError::new("E3008", at, "name exists"));
                }
            }
            StatementKind::Assign { target, .. } => {
                let base = match file[*target].kind {
                    ExprKind::Index { base, .. } => base,
                    _ => *target,
                };
                let ExprKind::Ref(parts) = &file[base].kind else {
                    return Err(invalid(at));
                };
                let name = eval::path(parts);
                let path = store
                    .resolve(&name)
                    .map_err(|_| eval::missing(store, parts, true))?;
                let array = store.data(path).map_err(|_| invalid(at))?;
                if written.insert(path) {
                    keep = array.bytes();
                }
            }
            _ => return Err(invalid(at)),
        }
        // The first write pays for the copy in the assignment code.
        // Later writes must leave room for the previous buffer as well.
        eval::statement(
            &mut staged,
            &functions,
            &file,
            statement,
            host,
            reserved.saturating_add(extra).saturating_add(parse_bytes),
        )?;
        extra = extra.checked_add(keep).ok_or_else(limit)?;
        if staged
            .value_bytes()
            .saturating_add(extra)
            .saturating_add(parse_bytes)
            > space
        {
            return Err(limit());
        }
    }
    Ok((staged, extra))
}
