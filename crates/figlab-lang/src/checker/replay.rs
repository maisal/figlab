//! Constraints involving several Quick Plot options. Checks that need the
//! current graph, source type or fit result use the semantic index or the execution host.

use super::*;

// Only the endpoints and list elements can be computed. Reject a scalar
// substituted for the entire range, list or enum in both checker modes.
pub(super) fn wrong_form(command: &str, rule: &Rule, kind: &ExprKind<'_>) -> bool {
    match (command, rule.name) {
        ("fit", "init" | "bounds") => !matches!(kind, ExprKind::Record(_)),
        ("fit", "range" | "points") => !matches!(kind, ExprKind::Range { .. }),
        ("fit", "replace") => {
            !matches!(kind, ExprKind::Literal(t) if matches!(t.text, "true" | "false"))
        }
        ("fit", "model" | "into") => !matches!(kind, ExprKind::Ref(_)),
        ("fit", "fix") | ("axis", "hidden") => !matches!(kind, ExprKind::List(_)),
        ("axis", "xlimits" | "ylimits") => {
            !matches!(kind, ExprKind::Ref(_) | ExprKind::Range { .. })
        }
        ("axis" | "plot", _) if rule.types == ["enum"] => !matches!(kind, ExprKind::Ref(_)),
        _ => false,
    }
}

fn word<'s>(file: &Parsed<'s>, id: ExprId) -> Option<&'s str> {
    match &file[id].kind {
        ExprKind::Ref(path) if path.len() == 1 => Some(path[0].text),
        _ => None,
    }
}

pub(super) fn literal<'s>(file: &Parsed<'s>, id: ExprId) -> Option<&'s str> {
    match file[id].kind {
        ExprKind::Literal(t) if t.kind == TokenKind::String => Some(&t.text[1..t.text.len() - 1]),
        _ => None,
    }
}

/// Read a numeric literal with optional parentheses and signs.
pub fn number(file: &Parsed<'_>, mut id: ExprId) -> Option<f64> {
    let mut sign = 1.0;
    loop {
        match file[id].kind {
            ExprKind::Unary { op, value } if op.text == "-" => {
                sign = -sign;
                id = value;
            }
            ExprKind::Group(value) => id = value,
            ExprKind::Literal(t) if t.kind == TokenKind::Number => {
                return Some(sign * t.text.parse::<f64>().ok()?);
            }
            ExprKind::Literal(t) if t.kind == TokenKind::Word => {
                return Some(sign * numeric_word(t.text));
            }
            _ => return None,
        }
    }
}

fn invalid(at: Position, message: &str) -> CommandError {
    CommandError::new("E4005", at, message)
}

fn missing(command: Token<'_>, field: &str) -> CommandError {
    CommandError::new(
        "E4006",
        command.start,
        format!("'{}' needs the option '{field}'", command.text),
    )
}

pub(super) fn check(
    file: &Parsed<'_>,
    name: Token<'_>,
    args: &[Argument<'_>],
    options: &[NamedValue<'_>],
    mode: &mut Mode<'_>,
) -> Result<(), CommandError> {
    let get = |key: &str| options.iter().find(|o| o.name.text == key).map(|o| o.value);
    let choice = |key: &str| get(key).and_then(|id| word(file, id));
    match name.text {
        "plot" => {
            if let Some(id) = get("barmode") {
                if choice("style") != Some("bars") {
                    mode.emit(invalid(file[id].start, "barmode requires style=bars"))?;
                }
                match word(file, id) {
                    Some("count" | "histogram") if args.len() > 2 => {
                        mode.emit(invalid(
                            file[id].start,
                            "give only the input column for counts or histograms",
                        ))?;
                    }
                    Some("group" | "stack") if args.len() == 2 => {
                        mode.emit(invalid(file[id].start, "give a category column with vs"))?;
                    }
                    _ => {}
                }
            }
            match (choice("barmode"), get("bins")) {
                (Some("histogram"), None) => mode.emit(missing(name, "bins"))?,
                (Some("histogram"), Some(_)) | (_, None) => {}
                (_, Some(id)) => {
                    mode.emit(invalid(file[id].start, "only histograms accept bins"))?
                }
            }
        }
        "style" => {
            if let Some(id) = get("overlay") {
                if args
                    .get(1)
                    .is_some_and(|arg| matches!(file[arg.value].kind, ExprKind::Index { .. }))
                {
                    mode.emit(invalid(
                        file[id].start,
                        "an overlay applies to the whole trace",
                    ))?;
                }
                if let Some(path) = literal(file, id)
                    && !path.is_empty()
                    && !path.strip_prefix("root.").is_some_and(|rest| {
                        rest.split('.')
                            .all(|part| figlab_core::names::validate_name(part).is_ok())
                    })
                {
                    mode.emit(invalid(
                        file[id].start,
                        "expected an absolute result folder or an empty string",
                    ))?;
                }
            }
        }
        "axis" if args.len() == 2 => {
            let position = word(file, args[1].value);
            const VIEW: [&str; 5] = ["xscale", "yscale", "xlimits", "ylimits", "hidden"];
            let both = position == Some("both");
            let axis = lookup("axis").expect("parsed axis command");
            for option in options {
                if axis.option(option.name.text).is_some()
                    && VIEW.contains(&option.name.text) != both
                {
                    mode.emit(invalid(
                        option.name.start,
                        "axis both has a separate set of options",
                    ))?;
                }
            }
            if both {
                for key in VIEW {
                    if get(key).is_none() {
                        mode.emit(missing(name, key))?;
                    }
                }
                if let (Some(x), Some(y)) = (get("xlimits"), get("ylimits")) {
                    check_limits(file, x, y, mode)?;
                }
                if let Some(id) = get("hidden")
                    && let ExprKind::List(items) = &file[id].kind
                {
                    let mut names = BTreeSet::new();
                    for &item in items {
                        if let Some(trace) = literal(file, item)
                            && (figlab_graph::Name::new(trace).is_err() || !names.insert(trace))
                        {
                            mode.emit(invalid(file[item].start, "expected distinct trace names"))?;
                        }
                    }
                }
            } else if let Some(id) = get("time") {
                if position != Some("bottom") {
                    mode.emit(invalid(file[id].start, "time requires the bottom axis"))?;
                } else if choice("time") == Some("calendar") && choice("scale") == Some("log") {
                    mode.emit(invalid(file[id].start, "a calendar axis must be linear"))?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn check_limits(
    file: &Parsed<'_>,
    x: ExprId,
    y: ExprId,
    mode: &mut Mode<'_>,
) -> Result<(), CommandError> {
    let auto = |id| word(file, id) == Some("auto");
    let range = |id: ExprId| matches!(file[id].kind, ExprKind::Range { .. });
    if (auto(x) && range(y)) || (auto(y) && range(x)) {
        return mode.emit(invalid(
            file[y].start,
            "set both limits to auto or give two ranges",
        ));
    }
    for id in [x, y] {
        if let ExprKind::Range { first, last } = file[id].kind {
            let (Some(a), Some(b)) = (first, last) else {
                mode.emit(invalid(file[id].start, "give both limits"))?;
                continue;
            };
            for bound in [a, b] {
                if literal(file, bound).is_some() {
                    mode.emit(CommandError::new(
                        "E4004",
                        file[bound].start,
                        "expected a numeric limit",
                    ))?;
                }
            }
            let lo = number(file, a);
            let hi = number(file, b);
            if lo.is_some_and(|v| !v.is_finite())
                || hi.is_some_and(|v| !v.is_finite())
                || lo.zip(hi).is_some_and(|(l, h)| l >= h)
            {
                mode.emit(invalid(
                    file[id].start,
                    "limits must be finite and increasing",
                ))?;
            }
        }
    }
    Ok(())
}
