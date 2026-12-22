//! Move or remove a subtree in the store's flat map.

use super::{OnConflict, Store};
use crate::names::NameError;
use std::ops::Range;

/// A failed removal or move. No entry has changed.
#[derive(Debug, PartialEq, Eq)]
pub enum FolderError {
    /// A lookup, validation or destination conflict failed.
    Name(NameError),
    /// Removing this folder requires `recursive=true`.
    NotEmpty(String),
    /// The root must remain in place.
    Root,
    /// Moving a folder into itself or over an ancestor would overlap the two trees.
    OverlappingFolders,
    /// The paths and staging list exceed the budget or could not be reserved.
    TooLarge,
}

impl From<NameError> for FolderError {
    fn from(error: NameError) -> Self {
        Self::Name(error)
    }
}

impl FolderError {
    /// Diagnostic in spec/errors.json, when defined.
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Name(error) => Some(error.code()),
            Self::NotEmpty(_) => Some("E5009"),
            Self::Root | Self::OverlappingFolders | Self::TooLarge => None,
        }
    }
}

// The exact key sorts first, then its descendants (key + '.'). The next
// ASCII byte after '.' is '/'. Every legal name character sorts after it,
// so a sibling like "run1" stays outside the range for "run".
fn subtree(path: &str) -> Range<String> {
    let key = path.to_ascii_lowercase();
    let end = format!("{key}/");
    key..end
}

fn within(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('.'))
}

struct Rename {
    old_key: String,
    key: String,
    path: String,
}

struct MovePlan {
    renames: Vec<Rename>,
    current: Option<String>,
}

fn join(prefix: &str, suffix: &str) -> Result<String, FolderError> {
    let mut text = String::new();
    text.try_reserve_exact(prefix.len().saturating_add(suffix.len()))
        .map_err(|_| FolderError::TooLarge)?;
    text.push_str(prefix);
    text.push_str(suffix);
    Ok(text)
}

impl MovePlan {
    fn prepare(
        store: &Store,
        source: &str,
        destination: &str,
        budget: usize,
    ) -> Result<Self, FolderError> {
        let current = if within(&store.current, source) {
            Some(&store.current[source.len()..])
        } else if within(&store.current, destination) {
            Some("")
        } else {
            None
        };
        let paths = || {
            store
                .entries
                .range(subtree(source))
                .map(|(key, entry)| (key.as_str(), &entry.path[source.len()..]))
        };
        // Count all three String slots per rename at the native width on
        // both targets. A saturated size always exceeds the 2 GB ceiling.
        let size = |suffix: &str| destination.len().saturating_add(suffix.len());
        let mut bytes = current.map_or(0, size);
        let mut count = 0;
        for (old_key, suffix) in paths() {
            bytes = bytes
                .saturating_add(3 * 24)
                .saturating_add(old_key.len())
                .saturating_add(size(suffix).saturating_mul(2));
            if bytes > budget.min(2_000_000_000) {
                return Err(FolderError::TooLarge);
            }
            count += 1;
        }

        let current = current
            .map(|suffix| join(destination, suffix))
            .transpose()?;
        let mut renames = Vec::new();
        renames
            .try_reserve_exact(count)
            .map_err(|_| FolderError::TooLarge)?;
        for (old_key, suffix) in paths() {
            let path = join(destination, suffix)?;
            let mut key = join("", &path)?;
            key.make_ascii_lowercase();
            renames.push(Rename {
                old_key: join("", old_key)?,
                key,
                path,
            });
        }
        Ok(Self { renames, current })
    }
}

impl Store {
    /// Remove an array, variable or folder. If this removes the current folder,
    /// enter its nearest surviving parent.
    pub fn remove(&mut self, path: &str, recursive: bool) -> Result<(), FolderError> {
        let path = self.resolve(path)?.to_owned();
        let Some(parent_end) = path.rfind('.') else {
            return Err(FolderError::Root);
        };
        let range = subtree(&path);
        if !recursive && self.entries.range(range.clone()).nth(1).is_some() {
            return Err(FolderError::NotEmpty(path));
        }

        if within(&self.current, &path) {
            self.current.truncate(parent_end);
        }
        self.entries.extract_if(range, |_, _| true).for_each(drop);
        Ok(())
    }

    /// Rename an entry or move it to a new path under an existing folder.
    /// Descendants keep their relative names. The current folder follows a move.
    /// Pass the remaining byte budget after accounting for all live data.
    pub fn move_entry(
        &mut self,
        path: &str,
        destination: &str,
        policy: OnConflict,
        budget: usize,
    ) -> Result<(), FolderError> {
        let source = self.lookup(path)?;
        if source.path == "root" {
            return Err(FolderError::Root);
        }
        let destination = self.destination(destination)?;
        let key = destination.to_ascii_lowercase();
        if let Some(old) = self.entries.get(&key) {
            old.check_conflict(&destination, source.value.kind(), policy)?;
            if source.path == destination {
                return Ok(());
            }
        }
        if within(&destination, &source.path) || within(&source.path, &destination) {
            return Err(FolderError::OverlappingFolders);
        }

        // The two trees are disjoint. Removing the destination cannot
        // invalidate an old key, and every new key will be vacant.
        let plan = MovePlan::prepare(self, &source.path, &destination, budget)?;
        self.entries
            .extract_if(subtree(&destination), |_, _| true)
            .for_each(drop);
        for rename in plan.renames {
            let mut entry = self
                .entries
                .remove(&rename.old_key)
                .expect("checked source");
            entry.path = rename.path;
            self.entries.insert(rename.key, entry);
        }
        if let Some(current) = plan.current {
            self.current = current;
        }
        Ok(())
    }
}
