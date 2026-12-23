//! Stored graph settings and reversible operations (spec.md 8.1, ADR 0016).
//! Both the CLI and the browser's render module use [`apply`]. The caller
//! resolves arrays and checks their shapes before sending a trace.

pub mod model;
mod object;
mod value;

pub use model::{Axes, Axis, AxisRange, Font, Graph, Scale, Size, Style, Trace};
pub use value::{ArrayPath, Color, Length, Name};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Graphs in ID order. A trace ID is local to its graph.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Graph>")]
pub struct Model(Vec<Graph>);

impl TryFrom<Vec<Graph>> for Model {
    type Error = GraphError;

    fn try_from(mut graphs: Vec<Graph>) -> Result<Self, Self::Error> {
        // A case-sensitive sort need not put case variants next to one another.
        let mut ids = BTreeMap::new();
        for graph in &graphs {
            graph.check_traces()?;
            if let Some(other) = ids.insert(graph.id.as_str().to_ascii_lowercase(), &graph.id) {
                return Err(GraphError::conflict(graph.id.clone(), other));
            }
        }
        graphs.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        Ok(Self(graphs))
    }
}

impl Model {
    /// Saved graphs in ID order. The caller can write each file separately.
    pub fn graphs(&self) -> &[Graph] {
        &self.0
    }

    /// Look up a graph by its explicit name.
    pub fn get(&self, id: &str) -> Option<&Graph> {
        self.0.iter().find(|g| g.id.as_str() == id)
    }
}

/// A change to the graph model. The same format carries undo and redo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    remote = "Self",
    tag = "kind",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum Operation {
    /// Create a graph or restore a previous snapshot.
    CreateGraph {
        /// The full settings, usually an empty graph.
        graph: Graph,
        /// Allow replacement of an existing graph.
        replace: bool,
    },
    /// Add a line to an existing graph.
    AddTrace {
        /// The target graph ID.
        graph: Name,
        /// Array references and line settings.
        trace: Trace,
        /// Allow replacement in the same drawing position.
        replace: bool,
    },
    /// Remove a graph, for example to undo creation.
    RemoveGraph {
        /// The target graph ID.
        graph: Name,
    },
    /// Remove a trace from an existing graph.
    RemoveTrace {
        /// The target graph ID.
        graph: Name,
        /// The trace ID.
        trace: Name,
    },
}

/// A failure at the graph boundary. The runner supplies the source position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError {
    /// The graph or trace does not exist.
    Undefined(Name),
    /// The graph or trace already exists.
    Exists(Name),
    /// Two graph IDs would collide on a case-insensitive file system.
    CaseConflict {
        /// The requested name.
        name: Name,
        /// The graph already present.
        other: Name,
    },
    /// An ID or array path is malformed.
    InvalidName(String),
    /// The selected trace style does not fit the graph.
    InvalidStyle(&'static str),
    /// A plot dimension, font size or stroke width is invalid.
    InvalidLength {
        /// Original length literal.
        literal: String,
        /// Command option, absent when reading a standalone JSON length.
        option: Option<&'static str>,
    },
}

impl GraphError {
    fn conflict(name: Name, other: &Name) -> Self {
        if name == *other {
            Self::Exists(name)
        } else {
            Self::CaseConflict {
                name,
                other: other.clone(),
            }
        }
    }

    /// Code from `spec/errors.json`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Undefined(_) => "E3001",
            Self::CaseConflict { .. } => "E3003",
            Self::Exists(_) => "E3008",
            Self::InvalidName(_) => "E5006",
            Self::InvalidLength { .. } | Self::InvalidStyle(_) => "E4005",
        }
    }
}

impl std::fmt::Display for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: ", self.code())?;
        match self {
            Self::Undefined(name) => write!(f, "undefined name '{}'", name.as_str()),
            Self::Exists(name) => write!(f, "'{}' already exists", name.as_str()),
            Self::InvalidStyle(reason) => write!(f, "invalid value for option 'style': {reason}"),
            Self::InvalidName(name) => write!(f, "'{name}' is not a valid name"),
            Self::CaseConflict { name, other } => write!(
                f,
                "'{}' differs only in case from '{}' in the same folder",
                name.as_str(),
                other.as_str()
            ),
            Self::InvalidLength { literal, option } => {
                if let Some(option) = option {
                    write!(f, "invalid value for option '{option}': ")?;
                }
                write!(f, "'{literal}' must be a positive finite length")
            }
        }
    }
}

impl std::error::Error for GraphError {}

/// Apply one operation without modifying the input. On success the second
/// return value restores the original model, including trace order and labels.
pub fn apply(model: &Model, operation: Operation) -> Result<(Model, Operation), GraphError> {
    use Operation::*;

    let mut next = model.clone();
    let inverse = match operation {
        CreateGraph { graph, replace } => {
            graph.check_traces()?;
            if let Some(existing) = next
                .0
                .iter_mut()
                .find(|g| g.id.as_str().eq_ignore_ascii_case(graph.id.as_str()))
            {
                if !replace || graph.id != existing.id {
                    return Err(GraphError::conflict(graph.id, &existing.id));
                }
                CreateGraph {
                    graph: std::mem::replace(existing, graph),
                    replace: true,
                }
            } else {
                let id = graph.id.clone();
                let index = next.0.partition_point(|g| g.id < id);
                next.0.insert(index, graph);
                RemoveGraph { graph: id }
            }
        }
        RemoveGraph { graph } => {
            let index = next
                .0
                .iter()
                .position(|g| g.id == graph)
                .ok_or(GraphError::Undefined(graph))?;
            CreateGraph {
                graph: next.0.remove(index),
                replace: false,
            }
        }
        AddTrace {
            graph,
            trace,
            replace,
        } => {
            let target = next
                .0
                .iter_mut()
                .find(|g| g.id == graph)
                .ok_or_else(|| GraphError::Undefined(graph.clone()))?;
            target.insert_trace(trace, replace)?
        }
        RemoveTrace { graph, trace } => {
            let target = next
                .0
                .iter_mut()
                .find(|g| g.id == graph)
                .ok_or(GraphError::Undefined(graph))?;
            let index = target
                .traces
                .iter()
                .position(|t| t.id == trace)
                .ok_or(GraphError::Undefined(trace))?;
            // The trace can be in the middle of the drawing order.
            let original = target.clone();
            target.traces.remove(index);
            CreateGraph {
                graph: original,
                replace: true,
            }
        }
    };
    Ok((next, inverse))
}

impl Graph {
    /// Check a trace and its new axis settings together on a detached graph.
    /// A caller can publish the resulting snapshot as one reversible change.
    pub fn with_trace(mut self, trace: Trace, replace: bool) -> Result<Self, GraphError> {
        self.insert_trace(trace, replace)?;
        Ok(self)
    }

    // Only called on a private snapshot. Failed checks discard the whole edit.
    fn insert_trace(&mut self, trace: Trace, replace: bool) -> Result<Operation, GraphError> {
        use Operation::*;
        let graph = self.id.clone();
        let inverse = if let Some(existing) = self.traces.iter_mut().find(|t| t.id == trace.id) {
            if !replace {
                return Err(GraphError::Exists(trace.id));
            }
            AddTrace {
                graph,
                trace: std::mem::replace(existing, trace),
                replace: true,
            }
        } else {
            let inverse = if self.traces.is_empty() {
                // The first trace can also change both labels.
                let original = self.clone();
                self.axes.label_from(&trace);
                CreateGraph {
                    graph: original,
                    replace: true,
                }
            } else {
                RemoveTrace {
                    graph,
                    trace: trace.id.clone(),
                }
            };
            self.traces.push(trace);
            inverse
        };
        self.check_traces()?;

        Ok(inverse)
    }
}
