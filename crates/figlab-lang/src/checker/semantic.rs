//! Check a script against names and types alone. No samples, evaluation or I/O.

mod commands;
mod expressions;
mod scope;

use super::{CommandError, Rule, lookup};
use crate::{
    error_summary,
    functions::builtin_parameters,
    lexer::{Position, Token, TokenKind},
    parser::{Argument, ExprId, ExprKind, NamedValue, Parsed, Statement, StatementKind},
};
use figlab_core::{
    data::ElementType,
    shaped::Shape,
    store::{Index, Metadata},
};
use std::collections::{BTreeMap, BTreeSet};

/// The parts of a saved function signature needed at a call or fit.
#[derive(Clone, Debug)]
pub struct Signature {
    /// Number of inputs before the vertical bar.
    pub inputs: usize,
    /// Parameter names after the vertical bar, in order.
    pub parameters: Vec<String>,
}

/// Storage classes relevant to expressions. Integer storage uses numeric arithmetic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    /// Arithmetic, including date-time values.
    Number,
    /// String values.
    Text,
    /// Storage and copying only.
    Complex,
    /// The element type depends on a file or expression.
    Unknown,
}

/// Known dimensions, lengths and coordinate flags, in x, y, z, t order.
/// Missing metadata is different from an axis with no coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dimensions {
    rank: Option<usize>,
    lengths: Option<[u64; 4]>,
    coordinates: [Option<bool>; 4],
}

impl Dimensions {
    /// Only the rank is known, as after loading a file with explicit names.
    pub fn rank(rank: usize) -> Self {
        Self {
            rank: Some(rank),
            ..Self::default()
        }
    }

    /// Read the sizes and available coordinate flags from an index.
    pub fn known(shape: &[u64], coordinates: &[bool]) -> Self {
        let mut out = Self::rank(shape.len());
        if shape.len() <= 4 {
            let mut lengths = [0; 4];
            lengths[..shape.len()].copy_from_slice(shape);
            out.lengths = Some(lengths);
        }
        for (axis, &flag) in out.coordinates.iter_mut().zip(coordinates) {
            *axis = Some(flag);
        }
        out
    }

    fn conflicts(self, other: Self) -> bool {
        self.rank.zip(other.rank).is_some_and(|(a, b)| a != b)
            || self.lengths.zip(other.lengths).is_some_and(|(a, b)| a != b)
    }
}

/// The type of a name in a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A folder.
    Folder,
    /// A scalar variable.
    Variable(Element),
    /// An array and the available shape information.
    Array(Element, Dimensions),
}

/// An authoritative snapshot of the current folder, data names and user functions.
/// Graphs and sources have separate owners. Omit their maps when unavailable.
#[derive(Clone, Debug)]
pub struct Project {
    /// Absolute path, starting at root.
    pub current: String,
    /// Absolute paths, including intermediate folders.
    pub entries: BTreeMap<String, Entry>,
    /// Global function names. Built-ins are supplied by the checker.
    pub functions: BTreeMap<String, Signature>,
    /// Registered sources, independent of the current folder.
    pub sources: Option<BTreeSet<String>>,
    /// Graph names and their trace names.
    pub graphs: Option<BTreeMap<String, BTreeSet<String>>>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            current: "root".into(),
            entries: BTreeMap::from([("root".into(), Entry::Folder)]),
            functions: BTreeMap::new(),
            sources: None,
            graphs: None,
        }
    }
}

impl From<&Index> for Project {
    fn from(index: &Index) -> Self {
        let mut project = Self {
            current: index.current.clone(),
            ..Self::default()
        };
        for (path, value) in &index.entries {
            let entry = match value {
                Metadata::Folder => Entry::Folder,
                Metadata::Number => Entry::Variable(Element::Number),
                Metadata::Text => Entry::Variable(Element::Text),
                Metadata::Array {
                    element,
                    shape,
                    coordinates,
                } => Entry::Array(
                    match element {
                        ElementType::Text => Element::Text,
                        ElementType::Complex128 => Element::Complex,
                        _ => Element::Number,
                    },
                    match *shape {
                        Shape::Vector(n) => Dimensions::known(&[n as u64], coordinates),
                        Shape::Matrix { columns, rows } => {
                            Dimensions::known(&[columns as u64, rows as u64], coordinates)
                        }
                    },
                ),
            };
            project.entries.insert(path.clone(), entry);
        }
        project
    }
}

impl Project {
    /// Replace signatures with those from a checked set of function files.
    pub fn set_functions(&mut self, catalog: &crate::help::Catalog) {
        self.functions = catalog
            .functions()
            .map(|function| {
                (
                    function.name.clone(),
                    Signature {
                        inputs: function.inputs.len(),
                        parameters: function.parameters.iter().map(|p| p.name.clone()).collect(),
                    },
                )
            })
            .collect();
    }
}

/// Return parser and semantic diagnostics in physical source order.
/// With no project, unresolved external names are deferred. The script's
/// own declarations and every statically known type are still checked.
pub fn check(file: &Parsed<'_>, project: Option<&Project>) -> Vec<CommandError> {
    check_at(file, project, None, None).0
}

/// Names visible before the statement being edited, including local declarations.
#[derive(Debug, Default)]
pub struct Registries {
    /// Registered source names.
    pub sources: BTreeSet<String>,
    /// Trace names by graph.
    pub graphs: BTreeMap<String, BTreeSet<String>>,
}

pub(crate) fn check_at(
    file: &Parsed<'_>,
    project: Option<&Project>,
    statement: Option<usize>,
    unfinished: Option<&Statement<'_>>,
) -> (Vec<CommandError>, Option<Registries>) {
    let mut checker = Checker::new(project);
    // The worker already owns the original index. Avoid copying its names
    // back when no statement precedes the cursor.
    checker.cursor = statement.filter(|line| {
        file.statements
            .first()
            .or(unfinished)
            .is_some_and(|first| first.start.line < *line)
    });
    checker.block(file, &file.statements);
    // Only the strict tree contributes semantic diagnostics. The unfinished
    // loop can supply names to completion and hover in the same scope.
    let mut errors = std::mem::take(&mut checker.errors);
    if let Some(header) = unfinished
        && checker.cursor.is_some()
    {
        checker.block(file, std::slice::from_ref(header));
    }
    // A partial statement can be absent from the recovered tree.
    checker.capture(usize::MAX);
    errors.extend(
        file.errors
            .iter()
            .map(|e| CommandError::new(e.code, e.at, error_summary(e.code))),
    );
    errors.sort_by_key(|e| e.at);
    (errors, checker.registries)
}

// A function argument can be a number or an array. Its rank and element
// type are unknown. The function checker already handles purity and cycles.
pub(crate) fn check_body(file: &Parsed<'_>, body: ExprId, errors: &mut Vec<CommandError>) {
    let mut checker = Checker::new(None);
    checker.pure = true;
    if !checker.expression(file, body).value() {
        checker.mismatch(file[body].start);
    }
    errors.extend(checker.errors);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Type {
    Known(Entry),
    Unknown,
    Collection,
    Range,
}
use Entry::{Array, Folder, Variable};
use Type::{Known, Unknown};
const NUMBER: Type = Known(Variable(Element::Number));
const TEXT: Type = Known(Variable(Element::Text));

impl Type {
    fn dimensions(self) -> Option<Dimensions> {
        if let Known(Array(_, dims)) = self {
            Some(dims)
        } else {
            None
        }
    }

    fn conflicts(self, other: Self) -> bool {
        self.dimensions()
            .zip(other.dimensions())
            .is_some_and(|(a, b)| a.conflicts(b))
    }

    fn element(self) -> Element {
        match self {
            Known(Variable(e) | Array(e, _)) => e,
            _ => Element::Unknown,
        }
    }

    fn number(self) -> bool {
        !matches!(self, Known(Folder) | Type::Collection | Type::Range)
            && matches!(self.element(), Element::Unknown | Element::Number)
    }

    fn scalar(self) -> bool {
        matches!(self, Unknown | Known(Variable(_)))
    }

    fn value(self) -> bool {
        matches!(self, Unknown | Known(Array(..) | Variable(_)))
    }

    fn scalar_number(self) -> bool {
        self.scalar() && self.number()
    }

    fn compatible(self, other: Self) -> bool {
        self.element() == Element::Unknown
            || other.element() == Element::Unknown
            || self.element() == other.element()
    }
}

struct Checker {
    project: Project,
    complete: bool,
    known_graphs: bool,
    known_sources: bool,
    cursor: Option<usize>,
    registries: Option<Registries>,
    dynamic_traces: BTreeSet<String>,
    // Some script effects (for example a load without names) add unknown children.
    open: BTreeSet<String>,
    locals: BTreeMap<String, Binding>,
    pure: bool,
    errors: Vec<CommandError>,
}

#[derive(Clone)]
struct Binding {
    ty: Type,
    path: Option<String>,
}

impl Checker {
    fn new(project: Option<&Project>) -> Self {
        Self {
            project: project.cloned().unwrap_or_default(),
            complete: project.is_some(),
            known_graphs: project.is_some_and(|p| p.graphs.is_some()),
            known_sources: project.is_some_and(|p| p.sources.is_some()),
            cursor: None,
            registries: None,
            dynamic_traces: BTreeSet::new(),
            open: BTreeSet::new(),
            locals: BTreeMap::new(),
            pure: false,
            errors: Vec::new(),
        }
    }

    // Capture once, before this statement can change any names. A recovered
    // statement after the cursor can also be the first one we reach.
    fn capture(&mut self, line: usize) {
        if self.cursor.is_some_and(|cursor| cursor <= line) {
            self.cursor = None;
            self.registries = Some(Registries {
                sources: self.project.sources.clone().unwrap_or_default(),
                graphs: self.project.graphs.clone().unwrap_or_default(),
            });
        }
    }

    fn error(&mut self, code: &'static str, at: Position) {
        self.errors
            .push(CommandError::new(code, at, error_summary(code)));
    }

    fn mismatch(&mut self, at: Position) -> Type {
        self.error("E4004", at);
        Unknown
    }
}
