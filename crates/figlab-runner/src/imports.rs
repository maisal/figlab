//! One staged source or load command. The host supplies a folder listing
//! for a wildcard and reads one file at a time. Drop the request to cancel.

use super::{Action, Host, Input, RunError, Session, error_summary, prepare};
use figlab_core::{
    data::WriteError,
    names::NameError,
    store::{OnConflict, Store},
};
use figlab_io::{FileMetadata, ImportError, file_names, load::Options, project::Project};
use figlab_lang::{
    lexer::Position,
    parser::{FileKind, parse},
};
use std::collections::{BTreeSet, VecDeque};

pub(super) struct Plan {
    pub pattern: String,
    pub at: Position,
    pub into: Option<String>,
    pub replace: bool,
    pub read: Options,
}

fn name_error(at: Position, error: NameError) -> RunError {
    RunError::new(error.code(), at, error_summary(error.code()))
}

// Match only the language's '*' wildcard. Use the literal prefix and
// suffix once, then consume the remaining fragments from left to right.
fn matches(pattern: &str, file: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(rest) = file.strip_prefix(parts.next().unwrap()) else {
        return false;
    };
    let Some(mut rest) = rest.strip_suffix(parts.next_back().unwrap()) else {
        return false;
    };
    for part in parts {
        let Some((_, after)) = rest.split_once(part) else {
            return false;
        };
        rest = after;
    }
    true
}

/// A pending operation keeps all new arrays separate from the session.
pub struct Import {
    source: String,
    at: Position,
    plan: Option<Box<Plan>>,
    files: Option<VecDeque<(String, String)>>,
    staged: Store,
    remaining: usize,
}

impl Import {
    /// A Quick Plot project starts with the source and the explicit names
    /// of the dropped columns. A basename alone cannot identify a source.
    pub fn initial_drop(project: &Project) -> Option<(String, BTreeSet<String>)> {
        let file = parse(FileKind::Command, project.history.as_bytes());
        let [first, second, ..] = file.statements.as_slice() else {
            return None;
        };
        let Action::Source(raw) = prepare::prepare(&file, first).ok()? else {
            return None;
        };
        let Action::Load { source, plan } = prepare::prepare(&file, second).ok()? else {
            return None;
        };
        if raw.text != "raw" || source.text != "raw" || plan.into.as_deref() != Some("root") {
            return None;
        }
        Some((plan.pattern, plan.read.names?.into_iter().collect()))
    }

    /// Name whose access the host must verify.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// A source registration has no file pattern.
    pub fn pattern(&self) -> Option<&str> {
        self.plan.as_ref().map(|plan| plan.pattern.as_str())
    }

    /// Upper bound for the next input buffer, before reading any bytes.
    pub fn input_limit(&self) -> usize {
        match (&self.plan, self.next_file()) {
            (Some(plan), Some(file)) => plan.read.input_limit(file, self.remaining),
            _ => 0,
        }
    }

    /// Leave room for other arrays already owned by the compute worker.
    pub fn reserve(&mut self, bytes: usize) {
        self.remaining = self.remaining.saturating_sub(bytes);
    }

    /// File-system errors have the source or file name's position.
    pub fn failure(&self, reason: impl Into<String>) -> RunError {
        let file = self
            .next_file()
            .or_else(|| self.pattern())
            .unwrap_or(&self.source);
        RunError::file(self.at, file, reason.into())
    }

    /// Resolve a wildcard in UTF-8 byte order. All names and conflicts
    /// are determined before making the first file request.
    pub fn select(&mut self, mut names: Vec<String>) -> Result<(), RunError> {
        let Some(pattern) = self.pattern() else {
            return Err(self.failure("no file requested"));
        };
        if self.files.is_some() {
            return Err(self.failure("files already selected"));
        }
        if pattern.contains('*') {
            names.retain(|name| matches(pattern, name));
            names.sort_unstable();
        } else {
            names = vec![pattern.to_owned()];
        }
        if names.is_empty() {
            return Err(self.failure("no matching files"));
        }
        let mut left = self.remaining;
        for name in &names {
            if matches!(name.as_str(), "" | "." | "..") || name.contains(['/', '\\', ':', '\0']) {
                return Err(self.failure("invalid file name"));
            }
            left = left
                .checked_sub(name.len().saturating_mul(6).saturating_add(1024))
                .ok_or_else(|| self.failure("file list exceeds the import memory budget"))?;
        }
        let stems = names
            .iter()
            .map(|name| {
                name.rsplit_once('.')
                    .map_or(name.as_str(), |(stem, _)| stem)
            })
            .collect::<Vec<_>>();
        let folders = file_names(&stems).map_err(|e| name_error(self.at, e))?;
        self.files = Some(names.into_iter().zip(folders).collect());
        self.remaining = left;
        Ok(())
    }

    /// Name to read next. No more files are needed after the last push.
    pub fn next_file(&self) -> Option<&str> {
        self.files.as_ref()?.front().map(|(file, _)| file.as_str())
    }

    /// Decode one complete file and stage its arrays privately.
    pub fn push(&mut self, input: Input) -> Result<(), RunError> {
        let Some((file, stem)) = self.files.as_ref().and_then(|files| files.front()) else {
            return Err(self.failure("unexpected input"));
        };
        let plan = self.plan.as_ref().unwrap();
        let meta = FileMetadata {
            name: file,
            modified_ms: input.modified_ms,
        };
        let arrays = plan
            .read
            .read(&input.bytes, meta, stem, self.remaining)
            .map_err(|e| match e {
                ImportError::File { reason, .. } => self.failure(reason),
                ImportError::Name(e) => name_error(self.at, e),
            })?;
        let mut left = self.remaining;
        for (i, (name, array)) in arrays.iter().enumerate() {
            let path = plan
                .into
                .as_ref()
                .map_or(0, String::len)
                .saturating_add(stem.len())
                .saturating_add(name.len());
            // Use the same retained size that the store charges after commit.
            let bytes = array
                .stored_bytes(i == 0)
                .saturating_add(path.saturating_mul(4))
                .saturating_add(1024);
            left = left
                .checked_sub(bytes)
                .ok_or_else(|| self.failure("import exceeds the memory budget"))?;
        }
        if plan.pattern.contains('*') {
            self.staged
                .change_folder("root")
                .and_then(|()| self.staged.create_folder(stem, OnConflict::Reject))
                .and_then(|()| self.staged.change_folder(stem))
                .map_err(|e| name_error(self.at, e))?;
        }
        self.staged
            .insert_columns(arrays, OnConflict::Reject)
            .map_err(|e| match e {
                WriteError::Name(e) => name_error(self.at, e),
                _ => self.failure("invalid array"),
            })?;
        self.remaining = left;
        self.files.as_mut().unwrap().pop_front();
        Ok(())
    }

    /// Start a command against the registrations in an open folder.
    /// The worker supplies the total occupied size, including the store.
    pub fn for_project(
        project: &Project,
        command: &[u8],
        occupied: usize,
    ) -> Result<Self, RunError> {
        let session = Session {
            sources: project.sources.clone(),
            ..Session::default()
        };
        let mut pending = session.start_import(command)?;
        pending.reserve(occupied);
        Ok(pending)
    }

    /// Add data to the store that will actually be saved. The current
    /// table and graph inputs stay pinned until their views are rebuilt.
    pub fn commit_project(
        self,
        project: &mut Project,
        displayed: &BTreeSet<String>,
    ) -> Result<(), RunError> {
        let Some(plan) = &self.plan else {
            project.sources.insert(self.source);
            return Ok(());
        };
        if !self.files.as_ref().is_some_and(VecDeque::is_empty) {
            return Err(self.failure("incomplete import"));
        }
        let traces = project
            .graphs
            .graphs()
            .iter()
            .flat_map(|g| g.traces())
            .flat_map(|t| [t.x.as_str(), t.y.as_str()])
            .collect::<std::collections::BTreeSet<_>>();
        project
            .store
            .merge_import_with(self.staged, plan.into.as_deref(), |path| {
                let visible = displayed.contains(path) || traces.contains(path);
                if plan.replace && !visible {
                    OnConflict::Replace
                } else {
                    OnConflict::Reject
                }
            })
            .map_err(|e| name_error(self.at, e))
    }

    /// Publish only a complete command. A registration is committed after
    /// the host has verified access to the named source.
    pub fn commit(self, session: &mut Session) -> Result<(), RunError> {
        if self.plan.is_none() {
            session.sources.insert(self.source);
            return Ok(());
        }
        if !self.files.as_ref().is_some_and(VecDeque::is_empty) {
            return Err(self.failure("incomplete import"));
        }
        let plan = self.plan.unwrap();
        let policy = if plan.replace {
            OnConflict::Replace
        } else {
            OnConflict::Reject
        };
        session
            .store
            .merge_import(self.staged, plan.into.as_deref(), policy)
            .map_err(|e| name_error(self.at, e))
    }
}

impl Session {
    /// Parse one import command for a host that drives I/O itself.
    pub fn start_import(&self, command: &[u8]) -> Result<Import, RunError> {
        let file = parse(FileKind::Command, command);
        if let Some(error) = file.errors.first() {
            return Err((*error).into());
        }
        let [statement] = &file.statements[..] else {
            return Err(RunError::new(
                "E5011",
                Position { line: 1, column: 1 },
                "expected one import command",
            ));
        };
        self.begin_import(prepare::prepare(&file, statement)?)
    }

    fn begin_import(&self, action: Action<'_>) -> Result<Import, RunError> {
        let (source, at, plan) = match action {
            Action::Source(name) => {
                if !self.sources.contains(name.text) {
                    figlab_io::project::validate_source_names(self.sources().chain([name.text]))
                        .map_err(|e| RunError::file(name.start, name.text, e.to_string()))?;
                }
                (name.text, name.start, None)
            }
            Action::Load { source, plan } => {
                if !self.sources.contains(source.text) {
                    return Err(RunError::new(
                        "E3001",
                        source.start,
                        format!("undefined source '{}'", source.text),
                    ));
                }
                (source.text, plan.at, Some(plan))
            }
            _ => {
                return Err(RunError::new(
                    "E5011",
                    Position { line: 1, column: 1 },
                    "expected source or load",
                ));
            }
        };
        Ok(Import {
            source: source.into(),
            at,
            plan,
            files: None,
            staged: Store::default(),
            remaining: self.procedure_budget(),
        })
    }

    pub(super) async fn import(
        &mut self,
        host: &mut impl Host,
        action: Action<'_>,
    ) -> Result<(), RunError> {
        let mut pending = self.begin_import(action)?;
        if let Some(pattern) = pending.pattern() {
            let names = if pattern.contains('*') {
                host.files(pending.source())
                    .await
                    .map_err(|e| pending.failure(e))?
            } else {
                Vec::new()
            };
            pending.select(names)?;
            while let Some(file) = pending.next_file() {
                let input = host
                    .read_file(pending.source(), file, pending.input_limit())
                    .await
                    .map_err(|e| pending.failure(e))?;
                pending.push(input)?;
            }
        } else if !self.sources.contains(pending.source()) {
            host.check_source(pending.source())
                .await
                .map_err(|e| pending.failure(e))?;
        }
        pending.commit(self)
    }
}
