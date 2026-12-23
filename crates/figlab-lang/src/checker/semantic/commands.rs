//! Check the argument forms that depend on names and expression results.
//! Apply a successful command's declarations to the local index only.

use super::*;
use crate::checker::replay::literal;

fn path<'p, 's>(file: &'p Parsed<'s>, id: ExprId) -> Option<&'p [Token<'s>]> {
    if let ExprKind::Ref(parts) = &file[id].kind {
        Some(parts)
    } else {
        None
    }
}

fn word<'s>(file: &Parsed<'s>, id: ExprId) -> Option<&'s str> {
    let [token] = path(file, id)? else {
        return None;
    };
    Some(token.text)
}

fn option(options: &[NamedValue<'_>], key: &str) -> Option<ExprId> {
    Some(options.iter().find(|v| v.name.text == key)?.value)
}

fn literal_trace(file: &Parsed<'_>, id: ExprId) -> Option<String> {
    let ExprKind::Literal(t) = file[expressions::ungroup(file, id)].kind else {
        return None;
    };
    Some(
        t.text
            .strip_prefix('"')?
            .strip_suffix('"')?
            .replace("\"\"", "\""),
    )
}

impl Checker {
    pub(super) fn command(
        &mut self,
        file: &Parsed<'_>,
        name: Token<'_>,
        args: &[Argument<'_>],
        options: &[NamedValue<'_>],
        before: usize,
    ) {
        let command = lookup(name.text).expect("the parser and checker share a command table");
        let categories = match (
            name.text,
            option(options, "barmode").and_then(|id| word(file, id)),
        ) {
            ("plot", Some("count")) => Some("y"),
            ("plot", Some("group" | "stack")) => Some("x"),
            _ => None,
        };
        for (arg, rule) in args.iter().zip(command.args) {
            if !rule.missing_vs(arg) {
                self.argument(
                    file,
                    arg.value,
                    rule,
                    name.text,
                    before,
                    categories == Some(rule.name),
                );
            }
        }
        for field in options {
            if let Some(rule) = command.option(field.name.text) {
                self.argument(file, field.value, rule, name.text, before, false);
                if field.name.text == "as"
                    && let Some(trace) = literal_trace(file, field.value)
                    && (figlab_graph::Name::new(&trace).is_err()
                        || figlab_core::names::is_reserved(&trace)
                        || lookup(&trace).is_some())
                {
                    self.error("E5006", file[field.value].start);
                }
            }
        }
        let replace = option(options, "replace")
            .is_some_and(|id| matches!(file[id].kind,ExprKind::Literal(t) if t.text=="true"));
        // Model and parameter checks are independent of the input data.
        if name.text == "fit" {
            self.fit(file, options, replace, before);
            return;
        }
        if self.errors.len() != before || args.is_empty() {
            return;
        }
        let first = args[0].value;
        let at = file[first].start;
        match name.text {
            "mkdir" => {
                if let Some(parts) = path(file, first)
                    && let Some(key) = self.destination(parts, Folder, replace)
                {
                    self.clear_destination(&key);
                    self.project.entries.insert(key, Folder);
                }
            }
            "cd" => {
                if let Some(parts) = path(file, first) {
                    if let Some(folder) = self.lookup(parts, false).path {
                        self.project.current = folder;
                    }
                } else if let Some((parent, _)) = self.project.current.rsplit_once('.') {
                    self.project.current = parent.to_owned();
                }
            }
            "rm" | "mv" => {
                let Some(parts) = path(file, first) else {
                    return;
                };
                let source = self.lookup(parts, true);
                if let Some(key) = source.path
                    && key != "root"
                {
                    if name.text == "rm" {
                        self.remove(&key);
                    } else if let Known(entry) = source.ty
                        && let Some(target) = args.get(1).and_then(|arg| path(file, arg.value))
                        && let Some(dest) = self.destination(target, entry, replace)
                    {
                        self.rename(&key, &dest);
                    }
                }
            }
            "source" => {
                if let Some(name) = word(file, first) {
                    self.project
                        .sources
                        .get_or_insert_with(BTreeSet::new)
                        .insert(name.into());
                }
            }
            "load" => self.load(file, first, options, replace),
            "setcoord" => {
                if let Some(path) = path(file, first)
                    && let Some(key) = self.lookup(path, false).path
                    && let Some(Array(_, dim)) = self.project.entries.get_mut(&key)
                {
                    let axis = option(options, "dim")
                        .and_then(|id| word(file, id))
                        .unwrap_or("x");
                    let Some(index) = ["x", "y", "z", "t"].iter().position(|&a| a == axis) else {
                        return;
                    };
                    if dim.rank.is_some_and(|n| index >= n) {
                        self.error("E4005", file[option(options, "dim").unwrap_or(first)].start);
                    } else {
                        dim.coordinates[index] = Some(true);
                    }
                }
            }
            "graph" => {
                let Some(graph) = word(file, first) else {
                    return;
                };
                let graphs = self.project.graphs.get_or_insert_with(BTreeMap::new);
                if graphs
                    .keys()
                    .any(|key| key != graph && key.eq_ignore_ascii_case(graph))
                {
                    self.error("E3003", at);
                } else if !replace && graphs.contains_key(graph) {
                    self.error("E3008", at);
                } else {
                    graphs.insert(graph.into(), BTreeSet::new());
                    self.dynamic_traces.remove(graph);
                }
            }
            "axis" => {
                if let Some(graph) = word(file, first)
                    && let Some(id) = option(options, "hidden")
                    && let ExprKind::List(items) = &file[id].kind
                {
                    self.hidden(file, graph, items);
                }
            }
            "plot" | "image" | "style" | "colorbar" | "unplot" => {
                if let Some(id) = option(options, "overlay")
                    && let Some(folder) = literal(file, id)
                    && !folder.is_empty()
                {
                    // The replay form check established an absolute path.
                    // Use normal lookup so imports with unknown names stay open.
                    let start = file[id].start;
                    let parts: Vec<_> = folder
                        .split('.')
                        .map(|text| Token {
                            kind: TokenKind::Word,
                            text,
                            start,
                        })
                        .collect();
                    if !matches!(self.lookup(&parts, false).ty, Known(Folder) | Unknown) {
                        self.mismatch(start);
                    }
                }
                self.trace(file, name.text, args, options, replace)
            }
            _ => {}
        }
    }

    fn argument(
        &mut self,
        file: &Parsed<'_>,
        id: ExprId,
        rule: &Rule,
        command: &str,
        before: usize,
        categories: bool,
    ) {
        let expr = &file[id];
        let at = expr.start;
        if self.errors[before..].iter().any(|e| e.at == at) {
            return;
        }
        let field = Rule {
            types: rule.of,
            of: &[],
            ..*rule
        };
        match &expr.kind {
            ExprKind::Literal(_) | ExprKind::Parent => return, // Already checked by Rule::check.
            ExprKind::List(items) if rule.accepts("list") => {
                for &item in items {
                    self.argument(file, item, &field, command, before, false);
                }
                return;
            }
            ExprKind::Record(fields) if rule.accepts("record") => {
                for item in fields {
                    self.argument(file, item.value, &field, command, before, false);
                }
                return;
            }
            ExprKind::Ref(_)
                if rule.accepts("enum") || rule.accepts("color") || rule.accepts("topic") =>
            {
                return;
            }
            _ => {}
        }
        let parts = path(file, id);
        let single = word(file, id);
        let valid = if rule.accepts("graph") || rule.accepts("source") {
            if let Some(key) = single {
                let missing = if rule.accepts("graph") {
                    self.known_graphs
                        && self
                            .project
                            .graphs
                            .as_ref()
                            .is_some_and(|graphs| !graphs.contains_key(key))
                } else {
                    self.known_sources
                        && self
                            .project
                            .sources
                            .as_ref()
                            .is_some_and(|s| !s.contains(key))
                };
                if missing {
                    self.error("E3001", at);
                }
            }
            single.is_some()
        } else if rule.accepts("trace") {
            if let ExprKind::Index { base, selections } = &expr.kind {
                let types: Vec<_> = selections
                    .iter()
                    .map(|s| self.expression(file, s.value))
                    .collect();
                self.index(
                    file,
                    at,
                    Known(Array(Element::Number, Dimensions::rank(1))),
                    selections,
                    &types,
                );
                word(file, *base).is_some()
            } else {
                single.is_some()
            }
        } else if rule.accepts("model") || rule.accepts("name") {
            single.is_some()
                || (parts.is_some()
                    && matches!(command, "mkdir" | "mv" | "fit")
                    && rule.of.is_empty()
                    && !matches!(rule.name, "model" | "fix"))
        } else if rule.accepts("folder") && command == "load" {
            parts.is_some()
        } else if rule.accepts("ref") || rule.accepts("folder") {
            if let Some(path) = parts {
                let ty = self.lookup(path, false).ty;
                rule.accepts("ref") || matches!(ty, Known(Folder) | Unknown)
            } else {
                false
            }
        } else if !rule
            .types
            .iter()
            .any(|t| matches!(*t, "array" | "number" | "integer" | "string" | "range"))
        {
            false
        } else {
            let ty = self.expression(file, id);
            match ty {
                Unknown => true,
                Known(Array(element, dims)) => {
                    let valid_element = if categories {
                        matches!(element, Element::Text | Element::Unknown)
                    } else {
                        !matches!(command, "plot" | "fit" | "image")
                            || matches!(element, Element::Number | Element::Unknown)
                            || (command == "plot" && rule.name == "x" && element == Element::Text)
                    };
                    rule.accepts("array")
                        && (rule.dims.is_empty()
                            || dims.rank.is_none_or(|r| rule.dims.contains(&r)))
                        && valid_element
                }
                Known(Variable(e)) => {
                    (rule.accepts("string") && matches!(e, Element::Text | Element::Unknown))
                        || ((rule.accepts("number") || rule.accepts("integer")) && ty.number())
                }
                Type::Range => rule.accepts("range"),
                _ => false,
            }
        };
        if !valid {
            self.errors.push(rule.mismatch(at));
        }
    }

    fn remove(&mut self, key: &str) {
        let prefix = format!("{key}.");
        self.project
            .entries
            .retain(|k, _| k != key && !k.starts_with(&prefix));
        self.open.retain(|k| k != key && !k.starts_with(&prefix));
    }

    // Replacing an ancestor removes the previous current folder (spec.md 5.2).
    fn clear_destination(&mut self, key: &str) {
        if self.project.current.starts_with(&format!("{key}.")) {
            self.project.current = key.to_owned();
        }
        self.remove(key);
    }

    fn rename(&mut self, from: &str, to: &str) {
        let prefix = format!("{from}.");
        let rename = |key: &str| {
            (key == from || key.starts_with(&prefix)).then(|| format!("{to}{}", &key[from.len()..]))
        };
        let moved: Vec<_> = self
            .project
            .entries
            .iter()
            .filter_map(|(k, &v)| Some((rename(k)?, v)))
            .collect();
        let open: Vec<_> = self.open.iter().filter_map(|k| rename(k)).collect();
        let current = rename(&self.project.current);
        self.remove(from);
        self.clear_destination(to);
        if let Some(new) = current {
            self.project.current = new;
        }
        self.project.entries.extend(moved);
        self.open.extend(open);
    }

    fn load(
        &mut self,
        file: &Parsed<'_>,
        first: ExprId,
        options: &[NamedValue<'_>],
        replace: bool,
    ) {
        let folder = if let Some(id) = option(options, "into") {
            if word(file, id) == Some("root") {
                "root".to_owned()
            } else if let Some(local) = word(file, id).and_then(|name| self.locals.get(name)) {
                // Loading into a folder uses the loop variable as a reference.
                // It does not assign a new value to the variable.
                if !matches!(local.ty, Known(Folder) | Unknown) {
                    self.mismatch(file[id].start);
                    return;
                }
                let Some(key) = local.path.clone() else {
                    return;
                };
                key
            } else {
                let Some(parts) = path(file, id) else { return };
                let Some(key) = self.destination(parts, Folder, true) else {
                    return;
                };
                key
            }
        } else {
            self.project.current.clone()
        };
        let before = self.errors.len();
        let rank = if option(options, "layout").and_then(|id| word(file, id)) == Some("matrix") {
            2
        } else {
            1
        };
        let array = Array(Element::Unknown, Dimensions::rank(rank));
        let mut created = BTreeMap::new();
        if let Some(id) = option(options, "names")
            && let ExprKind::List(names) = &file[id].kind
            && matches!(file[first].kind,ExprKind::Literal(t) if !t.text.contains('*'))
        {
            for &id in names {
                let Some(name) = word(file, id) else { return };
                let key = format!("{folder}.{name}");
                let at = file[id].start;
                self.available(&key, array, replace, at);
                if let Some(old) = created.insert(key.to_ascii_lowercase(), key.clone()) {
                    self.error(if old == key { "E3008" } else { "E3003" }, at);
                }
            }
        } else {
            self.open.insert(folder.clone());
        }
        if before == self.errors.len() {
            self.project.entries.insert(folder, Folder);
            self.project
                .entries
                .extend(created.into_values().map(|key| (key, array)));
        }
    }

    fn fit(&mut self, file: &Parsed<'_>, options: &[NamedValue<'_>], replace: bool, before: usize) {
        let Some(model) = option(options, "model") else {
            return;
        };
        let Some(name) = word(file, model) else {
            return;
        };
        let definition = crate::checker::MODELS.iter().find(|m| m.0 == name);
        let (params, derived) = if let Some(&(_, params, derived)) = definition {
            (params.to_vec(), derived)
        } else if let Some(sig) = self.project.functions.get(name) {
            if sig.inputs != 1 || sig.parameters.is_empty() {
                self.error("E4011", file[model].start);
                return;
            }
            (sig.parameters.iter().map(String::as_str).collect(), &[][..])
        } else if self.complete || builtin_parameters(name).is_some() {
            self.error(
                if self.complete && builtin_parameters(name).is_none() {
                    "E3001"
                } else {
                    "E4011"
                },
                file[model].start,
            );
            return;
        } else {
            (vec![], &[][..])
        };
        if !params.is_empty() {
            for field in options {
                let mut validate = |key: Token<'_>| {
                    if !params.contains(&key.text) {
                        self.errors.push(CommandError::new(
                            "E4005",
                            key.start,
                            format!("unknown parameter '{}' for '{name}'", key.text),
                        ));
                    }
                };
                match (field.name.text, &file[field.value].kind) {
                    ("init" | "bounds", ExprKind::Record(fields)) => {
                        fields.iter().for_each(|item| validate(item.name))
                    }
                    ("fix", ExprKind::List(ids)) => {
                        for &id in ids {
                            if let Some([token]) = path(file, id) {
                                validate(*token);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if before != self.errors.len() {
            return;
        }
        let mut entries = BTreeMap::from([("err".to_owned(), Folder)]);
        entries.insert("model_name".to_owned(), Variable(Element::Text));
        for &key in &params {
            entries.insert(format!("err.{key}"), Variable(Element::Number));
        }
        for &key in params.iter().chain(derived).chain(&[
            "chisq",
            "chisq_red",
            "npts",
            "iterations",
            "converged",
            "range_min",
            "range_max",
        ]) {
            entries.insert(key.into(), Variable(Element::Number));
        }
        for (key, rank) in [("covar", 2), ("curve", 1), ("resid", 1)] {
            entries.insert(key.into(), Array(Element::Number, Dimensions::rank(rank)));
        }
        let unknown = params.is_empty();
        let Some(target) = option(options, "into").and_then(|id| path(file, id)) else {
            return;
        };
        if let Some(folder) = self.destination(target, Folder, replace) {
            self.clear_destination(&folder);
            if unknown {
                self.open.insert(folder.clone());
                self.open.insert(format!("{folder}.err"));
            }
            self.project.entries.insert(folder.clone(), Folder);
            self.project.entries.extend(
                entries
                    .into_iter()
                    .map(|(k, v)| (format!("{folder}.{k}"), v)),
            );
        }
    }

    fn hidden(&mut self, file: &Parsed<'_>, graph: &str, items: &[ExprId]) {
        if self.dynamic_traces.contains(graph) {
            return;
        }
        let Some(traces) = self
            .project
            .graphs
            .as_ref()
            .and_then(|graphs| graphs.get(graph))
        else {
            return;
        };
        for &id in items {
            if let Some(trace) = literal(file, id)
                && !traces.contains(trace)
            {
                self.errors.push(CommandError::new(
                    "E3001",
                    file[id].start,
                    format!("undefined trace '{trace}' in '{graph}'"),
                ));
            }
        }
    }

    fn trace(
        &mut self,
        file: &Parsed<'_>,
        command: &str,
        args: &[Argument<'_>],
        options: &[NamedValue<'_>],
        replace: bool,
    ) {
        let [graph, arg, ..] = args else { return };
        let Some(graph) = word(file, graph.value) else {
            return;
        };
        let Some(traces) = self.project.graphs.as_mut().and_then(|g| g.get_mut(graph)) else {
            return;
        };
        let data = arg.value;
        if matches!(command, "plot" | "image") {
            let (name, at) = if let Some(id) = option(options, "as") {
                let Some(name) = literal_trace(file, id) else {
                    self.dynamic_traces.insert(graph.into());
                    return;
                };
                (name, file[id].start)
            } else if let Some(token) = path(file, data).and_then(|parts| parts.last()) {
                (token.text.to_owned(), token.start)
            } else {
                self.dynamic_traces.insert(graph.into());
                return;
            };
            if !traces.insert(name) && !replace {
                self.error("E3008", at);
            }
        } else {
            let base = if let ExprKind::Index { base, .. } = file[data].kind {
                base
            } else {
                data
            };
            let Some(name) = word(file, base) else { return };
            if !traces.contains(name) && !self.dynamic_traces.contains(graph) {
                self.error("E3001", file[base].start);
            } else if command == "unplot" {
                traces.remove(name);
            }
        }
    }
}
