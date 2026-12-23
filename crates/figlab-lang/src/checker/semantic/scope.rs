//! A script changes only a local index. The caller's project remains unchanged.

use super::*;
use crate::checker::{definition, statements};
use expressions::{literal_number, ungroup};

impl Checker {
    pub(super) fn block(&mut self, file: &Parsed<'_>, statements_in_block: &[Statement<'_>]) {
        for statement in statements_in_block {
            self.capture(statement.start.line);
            if let StatementKind::For {
                variable,
                iterable,
                body,
                end_line,
            } = &statement.kind
            {
                self.for_body(file, *variable, *iterable, body, *end_line);
                continue;
            }
            let before = self.errors.len();
            statements(
                file,
                std::slice::from_ref(statement),
                !self.locals.is_empty(),
                &mut self.errors,
            );
            match &statement.kind {
                StatementKind::Define {
                    keyword,
                    target,
                    value,
                } => {
                    let ty = self.expression(file, *value);
                    let entry = match (keyword.text, ty) {
                        ("let", Known(Variable(_))) => Variable(ty.element()),
                        ("let", Unknown) => Variable(Element::Unknown),
                        ("array", Known(a @ Array(..))) => a,
                        ("array", Unknown) => Array(Element::Unknown, Dimensions::default()),
                        _ => {
                            self.mismatch(file[*value].start);
                            continue;
                        }
                    };
                    if self.errors.len() == before
                        && let Some(path) = self.destination(target, entry, true)
                    {
                        self.project.entries.insert(path, entry);
                    }
                }
                StatementKind::Evaluate(id) => {
                    if !self.expression(file, *id).value() {
                        self.mismatch(file[*id].start);
                    }
                }
                StatementKind::Assign { target, op, value } => {
                    let at = file[*target].start;
                    let (base, selections) = match &file[*target].kind {
                        ExprKind::Index { base, selections } => (*base, Some(selections)),
                        _ => (*target, None),
                    };
                    let ExprKind::Ref(path) = &file[base].kind else {
                        unreachable!()
                    };
                    let mut dest = self.lookup(path, true).ty;
                    if let Some(s) = selections {
                        let types: Vec<_> =
                            s.iter().map(|a| self.expression(file, a.value)).collect();
                        dest = self.index(file, at, dest, s, &types);
                    }
                    let mut rhs = self.expression(file, *value);
                    if op.text != "=" {
                        rhs = self.binary(*op, dest, rhs);
                    }
                    if dest.conflicts(rhs)
                        || (selections.is_some()
                            && matches!(dest, Known(Variable(_)))
                            && matches!(rhs, Known(Array(..))))
                    {
                        self.error("E5003", at);
                    } else if !dest.value()
                        || !rhs.value()
                        || !dest.compatible(rhs)
                        || (matches!(dest, Known(Variable(_))) && !rhs.scalar())
                    {
                        self.mismatch(at);
                    }
                }
                StatementKind::Command {
                    name,
                    args,
                    options,
                } => {
                    self.command(file, *name, args, options, before);
                }
                _ => {}
            }
        }
    }

    // Resolve path components in order. A missing prefix always points at
    // that prefix. Only the final component of a write can give E3007.
    pub(super) fn lookup(&mut self, path: &[Token<'_>], write: bool) -> Binding {
        let unknown = Binding {
            ty: Unknown,
            path: None,
        };
        if self.pure {
            return unknown;
        }
        let first = path[0];
        let mut start = 0;
        let mut current = if let Some(local) = self.locals.get(first.text) {
            if write && path.len() == 1 {
                self.error("E3006", first.start);
                return unknown;
            }
            start = 1;
            local.clone()
        } else if first.text == "root" {
            start = 1;
            Binding {
                ty: Known(Folder),
                path: Some("root".into()),
            }
        } else {
            Binding {
                ty: Known(Folder),
                path: Some(self.project.current.clone()),
            }
        };
        for (i, part) in path.iter().enumerate().skip(start) {
            if !matches!(current.ty, Known(Folder) | Unknown) {
                self.error("E3002", path[i - 1].start);
                return unknown;
            }
            let Some(parent) = current.path else {
                return unknown;
            };
            let key = format!("{parent}.{}", part.text);
            let entry = self.project.entries.get(&key).copied();
            if entry.is_none()
                && self.complete
                && !self.open.contains(&parent)
                && current.ty != Unknown
            {
                self.error(
                    if write && i + 1 == path.len() {
                        "E3007"
                    } else {
                        "E3001"
                    },
                    part.start,
                );
                return unknown;
            }
            current = Binding {
                ty: entry.map_or(Unknown, Known),
                path: Some(key),
            };
        }
        current
    }

    pub(super) fn destination(
        &mut self,
        path: &[Token<'_>],
        entry: Entry,
        replace: bool,
    ) -> Option<String> {
        let (name, prefix) = path.split_last()?;
        let parent = if prefix.is_empty() {
            if self.locals.contains_key(name.text) {
                self.error("E3006", name.start);
                return None;
            }
            self.project.current.clone()
        } else {
            let parent = self.lookup(prefix, false);
            if !matches!(parent.ty, Known(Folder) | Unknown) {
                self.error("E3002", prefix.last()?.start);
                return None;
            }
            parent.path?
        };
        let key = format!("{parent}.{}", name.text);
        self.available(&key, entry, replace, name.start)
            .then_some(key)
    }

    pub(super) fn available(&mut self, key: &str, new: Entry, replace: bool, at: Position) -> bool {
        if let Some(old) = self.project.entries.get(key) {
            if std::mem::discriminant(old) != std::mem::discriminant(&new) {
                self.error("E3002", at);
            } else if !replace {
                self.error("E3008", at);
            } else {
                return true;
            }
        } else if self
            .project
            .entries
            .keys()
            .any(|s| s.eq_ignore_ascii_case(key))
        {
            self.error("E3003", at);
        } else {
            return true;
        }
        false
    }

    fn for_body(
        &mut self,
        file: &Parsed<'_>,
        variable: Token<'_>,
        iterable: ExprId,
        body: &[Statement<'_>],
        end_line: usize,
    ) {
        let name = variable.text;
        let header = self.errors.len();
        definition(std::slice::from_ref(&variable), &mut self.errors);
        let absolute = format!("{}.{name}", self.project.current);
        if self.locals.contains_key(name) || self.project.entries.contains_key(&absolute) {
            self.error("E3005", variable.start);
        }
        let mut bindings = Vec::new();
        let mut empty = false;
        let iterable = ungroup(file, iterable);
        let fallback = match &file[iterable].kind {
            ExprKind::Range { first, last } => {
                self.expression(file, iterable);
                for &id in first.iter().chain(last) {
                    self.integer_bound(file, id);
                }
                empty = first
                    .and_then(|id| literal_number(file, id))
                    .zip(last.and_then(|id| literal_number(file, id)))
                    .is_some_and(|(a, b)| a > b);
                NUMBER
            }
            ExprKind::Array(ids) => {
                empty = ids.is_empty();
                let mut ty = None;
                for &id in ids {
                    let item = self.expression(file, id);
                    if !item.scalar() {
                        self.mismatch(file[id].start);
                    }
                    ty = Some(if ty.is_some_and(|old| old != item) {
                        Unknown
                    } else {
                        item
                    });
                }
                ty.unwrap_or(Unknown)
            }
            ExprKind::Call { name, args, .. } if matches!(name.text, "folders" | "arrays") => {
                let before = self.errors.len();
                self.expression(file, iterable);
                let folders = name.text == "folders";
                if self.complete
                    && self.errors.len() == before
                    && let [arg] = args.as_slice()
                    && let ExprKind::Ref(path) = &file[ungroup(file, *arg)].kind
                    && let Some(parent) = self.lookup(path, false).path
                {
                    for (key, &entry) in &self.project.entries {
                        if key
                            .rsplit_once('.')
                            .is_some_and(|(folder, _)| folder == parent)
                            && (folders && entry == Folder
                                || !folders && matches!(entry, Array(..)))
                        {
                            bindings.push(Binding {
                                ty: Known(entry),
                                path: Some(key.clone()),
                            });
                        }
                    }
                    empty = bindings.is_empty()
                        && !self.open.contains(&parent)
                        && self.project.entries.get(&parent) == Some(&Folder);
                }
                if folders {
                    Known(Folder)
                } else {
                    Known(Array(Element::Unknown, Dimensions::default()))
                }
            }
            _ => {
                self.expression(file, iterable);
                self.mismatch(file[iterable].start)
            }
        };
        if bindings.is_empty() {
            bindings.push(Binding {
                ty: fallback,
                path: None,
            });
        }
        // An empty or invalid loop still needs body diagnostics. Discard
        // its declarations and other changes after checking the body.
        let restore = (empty || self.errors.len() != header).then(|| {
            (
                self.project.clone(),
                self.open.clone(),
                self.dynamic_traces.clone(),
            )
        });
        let outer = self.locals.remove(name);
        let mut seen = BTreeSet::new();
        for binding in bindings {
            self.locals.insert(name.into(), binding);
            let before = self.errors.len();
            self.block(file, body);
            // A trailing incomplete statement has no node. Its cursor still
            // needs this iteration's names before the loop scope is restored.
            self.capture(end_line - 1);
            let mut body_errors = self.errors.split_off(before);
            body_errors.retain(|e| seen.insert((e.at, e.code, e.message.clone())));
            self.errors.extend(body_errors);
        }
        self.locals.remove(name);
        if let Some(previous) = outer {
            self.locals.insert(name.into(), previous);
        }
        if let Some((project, open, traces)) = restore {
            self.project = project;
            self.open = open;
            self.dynamic_traces = traces;
        }
    }
}
