//! Named arrays, variables and folders. Source registrations live outside this store.

mod folders;
pub use folders::FolderError;

use crate::array::{Coordinates, NumericArray};
use crate::data::{Array, ElementType, Stored, TextValue, WriteError};
use crate::names::{NameError, validate_name};
use crate::shaped::{self, Shape};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// What to do when the destination already exists with the same kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnConflict {
    /// Reject the operation (the default for commands).
    Reject,
    /// Replace the previous value, as in `replace=true`.
    Replace,
}

/// Scalar values from `let`. Assignment preserves the type.
#[derive(Debug, Clone, PartialEq)]
pub enum Variable {
    /// A binary64 number.
    Number(f64),
    /// UTF-8 text.
    Text(String),
}

/// The complete per-name information sent to the language service.
#[derive(Debug, PartialEq, Eq)]
pub enum Metadata {
    /// A folder, including the root.
    Folder,
    /// A numeric variable.
    Number,
    /// A string variable.
    Text,
    /// An array with one coordinate flag per dimension.
    Array {
        /// Storage type, before arithmetic.
        element: ElementType,
        /// Size and rank.
        shape: Shape,
        /// Whether the coordinates are set, with x first.
        coordinates: Vec<bool>,
    },
}

/// A snapshot for the language service. It owns no array handles (ADR 0012).
#[derive(Debug, PartialEq, Eq)]
pub struct Index {
    /// Current absolute folder path.
    pub current: String,
    /// Metadata by case-sensitive absolute path.
    pub entries: BTreeMap<String, Metadata>,
}

#[derive(Debug, Clone)]
enum Value {
    Folder(String),
    Variable(Variable, String),
    Array(Box<Array>),
}

impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Self::Folder(_) => "folder",
            Self::Variable(..) => "variable",
            Self::Array(_) => "array",
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    path: String,
    value: Value,
}

impl Entry {
    fn wrong_kind(&self) -> NameError {
        NameError::KindConflict {
            name: self.path.clone(),
            kind: self.value.kind(),
        }
    }

    fn check_conflict(&self, path: &str, kind: &str, policy: OnConflict) -> Result<(), NameError> {
        if self.path != path {
            return Err(NameError::CaseConflict {
                name: path.into(),
                other: self.path.clone(),
            });
        }
        if self.value.kind() != kind {
            return Err(self.wrong_kind());
        }
        if policy == OnConflict::Reject {
            return Err(NameError::Duplicate(path.into()));
        }
        Ok(())
    }
}

/// A lookup result. Copy the absolute path into a graph to keep the reference
/// valid when the current folder changes.
#[derive(Debug)]
pub struct ResolvedArray<'a> {
    /// Fully qualified name, including `root.`.
    pub path: &'a str,
    /// A shared handle to this version of the samples in the compute worker.
    pub array: Rc<NumericArray>,
}

/// A namespace shared by arrays, variables and folders (language.md 7).
#[derive(Debug)]
pub struct Store {
    current: String,
    // Lowercase absolute paths detect case conflicts. Lookup also checks the
    // original spelling. A flat map avoids recursion for deeply nested folders.
    entries: BTreeMap<String, Entry>,
}

impl Default for Store {
    fn default() -> Self {
        let root = Entry {
            path: "root".into(),
            value: Value::Folder(String::new()),
        };
        Self {
            current: root.path.clone(),
            entries: BTreeMap::from([(root.path.clone(), root)]),
        }
    }
}

impl Store {
    /// Space occupied by values and notes. Count shared sample buffers
    /// once per name to leave room for later copy-on-write assignments.
    pub fn value_bytes(&self) -> usize {
        let mut preambles = BTreeSet::new();
        self.entries.values().fold(0usize, |bytes, entry| {
            bytes.saturating_add(match &entry.value {
                Value::Array(array) => {
                    let preamble = array.preamble();
                    array.stored_bytes(!preamble.is_empty() && preambles.insert(preamble.as_ptr()))
                }
                Value::Variable(Variable::Text(text), note) => {
                    text.capacity().saturating_add(note.capacity())
                }
                Value::Variable(Variable::Number(_), note) | Value::Folder(note) => note.capacity(),
            })
        })
    }

    fn snapshot_cost(&self, include_buffers: bool) -> Option<usize> {
        let mut cost = self.current.len();
        if include_buffers {
            cost = cost.checked_add(self.value_bytes())?;
        }
        for (key, entry) in &self.entries {
            let owned = match &entry.value {
                Value::Array(_) => 128,
                // value_bytes already includes scalar text and notes.
                _ if include_buffers => 0,
                Value::Variable(Variable::Text(text), note) => {
                    text.len().checked_add(note.len())?
                }
                Value::Variable(Variable::Number(_), note) | Value::Folder(note) => note.len(),
            };
            cost = cost
                // A fixed allowance for key, entry and tree node on both
                // wasm32 and native. Array handles take another 128 bytes.
                .checked_add(256)?
                .checked_add(key.len())?
                .checked_add(entry.path.len())?
                .checked_add(owned)?;
        }
        Some(cost)
    }

    /// Space for a retained undo entry, including every shared array
    /// buffer in case the live store replaces all of them.
    pub fn snapshot_bytes(&self) -> usize {
        self.snapshot_cost(true).unwrap_or(usize::MAX)
    }

    /// Stage a group of writes in this worker. Arrays share immutable buffers
    /// until written. Charge owned names, notes and scalar text before copying.
    /// The caller reserves any old sample buffers retained across writes.
    pub fn snapshot(&self, budget: usize) -> Option<(Self, usize)> {
        let cost = self.snapshot_cost(false)?;
        (cost <= budget).then(|| {
            (
                Self {
                    current: self.current.clone(),
                    entries: self.entries.clone(),
                },
                cost,
            )
        })
    }

    /// The absolute path of the current folder.
    pub fn current_folder(&self) -> &str {
        &self.current
    }

    fn absolute(&self, path: &str) -> String {
        if path == "root" || path.starts_with("root.") {
            path.into()
        } else {
            format!("{}.{path}", self.current)
        }
    }

    fn lookup(&self, path: &str) -> Result<&Entry, NameError> {
        let absolute = self.absolute(path);
        self.entries
            .get(&absolute.to_ascii_lowercase())
            .filter(|entry| entry.path == absolute)
            .ok_or_else(|| NameError::Undefined(path.into()))
    }

    /// Resolve an existing name to the absolute path to keep in a graph.
    pub fn resolve(&self, path: &str) -> Result<&str, NameError> {
        self.lookup(path).map(|entry| entry.path.as_str())
    }

    fn lookup_mut(&mut self, path: &str) -> Result<&mut Entry, NameError> {
        let absolute = self.absolute(path);
        self.entries
            .get_mut(&absolute.to_ascii_lowercase())
            .filter(|entry| entry.path == absolute)
            .ok_or_else(|| NameError::Undefined(path.into()))
    }

    pub(crate) fn folder(&self, path: &str) -> Result<&str, NameError> {
        let entry = self.lookup(path)?;
        match entry.value {
            Value::Folder(_) => Ok(&entry.path),
            _ => Err(entry.wrong_kind()),
        }
    }

    /// Borrow an array of any storage type by local, relative or absolute path.
    pub fn data(&self, path: &str) -> Result<&Array, NameError> {
        let entry = self.lookup(path)?;
        match &entry.value {
            Value::Array(array) => Ok(array),
            _ => Err(entry.wrong_kind()),
        }
    }

    /// Resolve a binary64 or date-time column for a plot.
    /// All selectors for this version share the same view and sample buffer.
    pub fn array(&self, path: &str) -> Result<ResolvedArray<'_>, NameError> {
        let entry = self.lookup(path)?;
        match &entry.value {
            Value::Array(array) => Ok(ResolvedArray {
                path: &entry.path,
                array: array
                    .column()
                    .ok_or_else(|| NameError::NotColumn(path.into()))?,
            }),
            _ => Err(entry.wrong_kind()),
        }
    }

    /// Enter an existing folder. At the root, `..` stays at the root.
    pub fn change_folder(&mut self, path: &str) -> Result<(), NameError> {
        if path == ".." {
            if let Some(end) = self.current.rfind('.') {
                self.current.truncate(end);
            }
        } else {
            self.current = self.folder(path)?.into();
        }
        Ok(())
    }

    fn destination(&self, path: &str) -> Result<String, NameError> {
        let (parent, name) = match path.rsplit_once('.') {
            Some((parent, name)) => (self.folder(parent)?, name),
            None => (self.current.as_str(), path),
        };
        validate_name(name)?;
        Ok(format!("{parent}.{name}"))
    }

    /// Create a folder under an existing parent. Replacing a folder clears its
    /// contents. If that removes the current folder, stay in the new folder.
    pub fn create_folder(&mut self, path: &str, policy: OnConflict) -> Result<(), NameError> {
        let path = self.destination(path)?;
        let key = path.to_ascii_lowercase();
        if let Some(old) = self.entries.get(&key) {
            old.check_conflict(&path, "folder", policy)?;
            let prefix = format!("{path}.");
            self.entries
                .retain(|_, entry| !entry.path.starts_with(&prefix));
            if self.current.starts_with(&prefix) {
                self.current.clone_from(&path);
            }
        }
        self.entries.insert(
            key,
            Entry {
                path,
                value: Value::Folder(String::new()),
            },
        );
        Ok(())
    }

    /// Publish a complete result folder. Validate the destination and its
    /// conflict policy before replacing anything. All names below the new
    /// folder are already valid and unique in the staging store.
    pub fn publish_folder(
        &mut self,
        path: &str,
        staged: Store,
        policy: OnConflict,
    ) -> Result<(), NameError> {
        let destination = self.destination(path)?;
        self.create_folder(&destination, policy)?;
        for mut entry in staged.entries.into_values() {
            entry.path = format!("{destination}{}", &entry.path["root".len()..]);
            self.entries.insert(entry.path.to_ascii_lowercase(), entry);
        }
        Ok(())
    }

    fn insert(&mut self, path: &str, value: Value, policy: OnConflict) -> Result<(), NameError> {
        let path = self.destination(path)?;
        let key = path.to_ascii_lowercase();
        if let Some(old) = self.entries.get(&key) {
            old.check_conflict(&path, value.kind(), policy)?;
        }
        self.entries.insert(key, Entry { path, value });
        Ok(())
    }

    /// Insert an array. Use `Replace` for an `array` definition.
    pub fn insert_array<A: TryInto<Array>>(
        &mut self,
        path: &str,
        array: A,
        policy: OnConflict,
    ) -> Result<(), WriteError>
    where
        A::Error: Into<WriteError>,
    {
        let array = array.try_into().map_err(Into::into)?;
        self.insert(path, Value::Array(Box::new(array)), policy)?;
        Ok(())
    }

    /// Insert a variable. Use `Replace` for `let`, even when changing type.
    pub fn insert_variable(
        &mut self,
        path: &str,
        value: Variable,
        policy: OnConflict,
    ) -> Result<(), NameError> {
        self.insert(path, Value::Variable(value, String::new()), policy)
    }

    /// Read a scalar value from the current or a named folder.
    pub fn variable(&self, path: &str) -> Result<&Variable, NameError> {
        let entry = self.lookup(path)?;
        match &entry.value {
            Value::Variable(variable, _) => Ok(variable),
            _ => Err(entry.wrong_kind()),
        }
    }

    fn assignment(&mut self, path: &str) -> Result<&mut Value, WriteError> {
        self.lookup_mut(path)
            .map(|entry| &mut entry.value)
            .map_err(|_| WriteError::Undefined(path.into()))
    }

    /// Assign an evaluated scalar to an existing variable of the same type.
    pub fn assign_variable(&mut self, path: &str, value: Variable) -> Result<(), WriteError> {
        let Value::Variable(old, _) = self.assignment(path)? else {
            return Err(WriteError::TypeMismatch);
        };
        if std::mem::discriminant(old) != std::mem::discriminant(&value) {
            return Err(WriteError::TypeMismatch);
        }
        *old = value;
        Ok(())
    }

    /// Assign an array of the same storage type without converting its values.
    /// The destination keeps its own attributes. The sample buffer is immutable.
    pub fn assign_array(&mut self, path: &str, rhs: &Array) -> Result<(), WriteError> {
        let remaining = crate::data::LIMIT.saturating_sub(self.value_bytes());
        let Value::Array(array) = self.assignment(path)? else {
            return Err(WriteError::TypeMismatch);
        };
        array.assign_array(rhs, remaining)
    }

    /// Copy a point or a range directly, checking any 64-bit sign change.
    /// The budget covers a private copy if the old buffer is still in use.
    pub fn assign_stored(
        &mut self,
        path: &str,
        selectors: Option<&[shaped::Selector]>,
        rhs: &Stored,
        budget: usize,
    ) -> Result<(), WriteError> {
        let Value::Array(array) = self.assignment(path)? else {
            return Err(WriteError::TypeMismatch);
        };
        array.assign_stored(selectors, rhs, budget)
    }

    /// Write a scalar or a complete numeric result, retaining all attributes.
    /// The byte budget is the remaining space after accounting for live data.
    pub fn assign_numbers(
        &mut self,
        path: &str,
        rhs: &shaped::Value,
        budget: usize,
    ) -> Result<(), WriteError> {
        let Value::Array(array) = self.assignment(path)? else {
            return Err(WriteError::TypeMismatch);
        };
        array.assign_numbers(None, rhs, budget)
    }

    /// Assign an evaluated numeric value to a point or slice. Use one
    /// selector per dimension. The budget covers a new sample buffer if a
    /// plot or another array still refers to the old one.
    pub fn assign_slice(
        &mut self,
        path: &str,
        selectors: &[shaped::Selector],
        rhs: &shaped::Value,
        budget: usize,
    ) -> Result<(), WriteError> {
        let Value::Array(array) = self.assignment(path)? else {
            return Err(WriteError::TypeMismatch);
        };
        array.assign_numbers(Some(selectors), rhs, budget)
    }

    /// Assign a string or string array to a whole array, point or slice.
    pub fn assign_text(
        &mut self,
        path: &str,
        selectors: Option<&[shaped::Selector]>,
        rhs: &TextValue,
        budget: usize,
    ) -> Result<(), WriteError> {
        let Value::Array(array) = self.assignment(path)? else {
            return Err(WriteError::TypeMismatch);
        };
        array.assign_text(selectors, rhs, budget)
    }

    /// Set or clear coordinates. Axis numbers start at zero (x).
    pub fn set_coordinates(
        &mut self,
        path: &str,
        axis: usize,
        coordinates: Option<Coordinates>,
    ) -> Result<(), WriteError> {
        let entry = self.lookup_mut(path)?;
        match &mut entry.value {
            Value::Array(array) => array.set_coordinates(axis, coordinates),
            _ => Err(entry.wrong_kind().into()),
        }
    }

    /// Set the unit of the samples, leaving coordinate units untouched.
    pub fn set_unit(&mut self, path: &str, unit: String) -> Result<(), NameError> {
        let entry = self.lookup_mut(path)?;
        match &mut entry.value {
            Value::Array(array) => {
                array.set_unit(unit);
                Ok(())
            }
            _ => Err(entry.wrong_kind()),
        }
    }

    /// Replace a note, including any shared metadata from an import.
    pub fn set_note(&mut self, path: &str, text: String) -> Result<(), NameError> {
        match &mut self.lookup_mut(path)?.value {
            Value::Folder(note) | Value::Variable(_, note) => *note = text,
            Value::Array(array) => array.set_note(text, Default::default()),
        }
        Ok(())
    }

    /// Read the note of any entry, including the original import metadata.
    pub fn note_lines(&self, path: &str) -> Result<Box<dyn Iterator<Item = &str> + '_>, NameError> {
        match &self.lookup(path)?.value {
            Value::Folder(note) | Value::Variable(_, note) => {
                Ok(Box::new(std::iter::once(note.as_str())))
            }
            Value::Array(array) => Ok(Box::new(array.note_lines())),
        }
    }

    /// Copy only the names, types, shapes and coordinate flags for checking.
    pub fn index(&self) -> Index {
        let entries = self
            .entries
            .values()
            .map(|entry| {
                let info = match &entry.value {
                    Value::Folder(_) => Metadata::Folder,
                    Value::Variable(Variable::Number(_), _) => Metadata::Number,
                    Value::Variable(Variable::Text(_), _) => Metadata::Text,
                    Value::Array(array) => Metadata::Array {
                        element: array.samples().element_type(),
                        shape: array.shape(),
                        coordinates: array.coordinates().iter().map(Option::is_some).collect(),
                    },
                };
                (entry.path.clone(), info)
            })
            .collect();
        Index {
            current: self.current.clone(),
            entries,
        }
    }

    /// Publish a staged import under an existing or new destination. Reuse
    /// folders without clearing unrelated entries. Check every path before
    /// changing the current store, including all matches of a wildcard.
    pub fn merge_import(
        &mut self,
        staged: Store,
        into: Option<&str>,
        policy: OnConflict,
    ) -> Result<(), NameError> {
        self.merge_import_with(staged, into, |_| policy)
    }

    /// Check the overwrite policy for every absolute path before installing
    /// any entry. A host can protect columns used by its active views.
    pub fn merge_import_with(
        &mut self,
        staged: Store,
        into: Option<&str>,
        policy: impl Fn(&str) -> OnConflict,
    ) -> Result<(), NameError> {
        let destination = match into {
            None => self.current.clone(),
            Some("root") => "root".to_owned(),
            Some(path) => self.destination(path)?,
        };
        let mut pending = BTreeMap::new();
        for mut entry in staged.entries.into_values() {
            let path = format!("{destination}{}", &entry.path["root".len()..]);
            let key = path.to_ascii_lowercase();
            if let Some(old) = self.entries.get(&key) {
                if matches!(entry.value, Value::Folder(_)) {
                    old.check_conflict(&path, "folder", OnConflict::Replace)?;
                    continue;
                }
                old.check_conflict(&path, entry.value.kind(), policy(&path))?;
            }
            entry.path = path;
            pending.insert(key, entry);
        }
        self.entries.extend(pending);
        Ok(())
    }

    /// Insert a whole file into the current folder. Column labels must be local
    /// names and unique within the file, even when replacing existing arrays.
    /// Nothing is written until all columns pass the checks.
    pub fn insert_columns<A: TryInto<Array>>(
        &mut self,
        columns: impl IntoIterator<Item = (String, A)>,
        policy: OnConflict,
    ) -> Result<(), WriteError>
    where
        A::Error: Into<WriteError>,
    {
        let mut pending = BTreeMap::<String, Entry>::new();
        for (name, array) in columns {
            validate_name(&name)?;
            let path = format!("{}.{name}", self.current);
            let key = path.to_ascii_lowercase();
            if let Some(old) = pending.get(&key) {
                old.check_conflict(&path, "array", OnConflict::Reject)?;
            }
            if let Some(old) = self.entries.get(&key) {
                old.check_conflict(&path, "array", policy)?;
            }
            pending.insert(
                key,
                Entry {
                    path,
                    value: Value::Array(Box::new(array.try_into().map_err(Into::into)?)),
                },
            );
        }
        self.entries.extend(pending);
        Ok(())
    }
}
