//! Named arrays and folders. Source registrations live outside this store.

use crate::array::NumericArray;
use crate::names::{NameError, validate_name};
use std::collections::BTreeMap;
use std::rc::Rc;

/// What to do when the destination already exists with the same kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnConflict {
    /// Reject the operation (the default for commands).
    Reject,
    /// Replace the previous value, as in `replace=true`.
    Replace,
}

#[derive(Debug)]
enum Value {
    Folder,
    Array(Rc<NumericArray>),
}

impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Array(_) => "array",
        }
    }
}

#[derive(Debug)]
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

/// A namespace shared by arrays and folders (language.md 7).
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
            value: Value::Folder,
        };
        Self {
            current: root.path.clone(),
            entries: BTreeMap::from([(root.path.clone(), root)]),
        }
    }
}

impl Store {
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

    fn folder(&self, path: &str) -> Result<&str, NameError> {
        let entry = self.lookup(path)?;
        match entry.value {
            Value::Folder => Ok(&entry.path),
            Value::Array(_) => Err(entry.wrong_kind()),
        }
    }

    /// Resolve a local name, a relative path, or an absolute path.
    pub fn array(&self, path: &str) -> Result<ResolvedArray<'_>, NameError> {
        let entry = self.lookup(path)?;
        match &entry.value {
            Value::Array(array) => Ok(ResolvedArray {
                path: &entry.path,
                array: Rc::clone(array),
            }),
            Value::Folder => Err(entry.wrong_kind()),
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
                value: Value::Folder,
            },
        );
        Ok(())
    }

    /// Insert an array into an existing folder.
    pub fn insert_array(
        &mut self,
        path: &str,
        array: NumericArray,
        policy: OnConflict,
    ) -> Result<(), NameError> {
        let path = self.destination(path)?;
        let key = path.to_ascii_lowercase();
        if let Some(old) = self.entries.get(&key) {
            old.check_conflict(&path, "array", policy)?;
        }
        self.entries.insert(
            key,
            Entry {
                path,
                value: Value::Array(Rc::new(array)),
            },
        );
        Ok(())
    }

    /// Insert a whole file into the current folder. Column labels must be local
    /// names and unique within the file, even when replacing existing arrays.
    /// Nothing is written until all columns pass the checks.
    pub fn insert_columns(
        &mut self,
        columns: impl IntoIterator<Item = (String, NumericArray)>,
        policy: OnConflict,
    ) -> Result<(), NameError> {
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
                    value: Value::Array(Rc::new(array)),
                },
            );
        }
        self.entries.extend(pending);
        Ok(())
    }
}
