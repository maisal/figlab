//! Narrow the checked command to a supported M2 form before looking up names.

use crate::RunError;
use figlab_graph::Graph;
use figlab_lang::{
    checker::{Command, check_arguments},
    lexer::{Position, Token, TokenKind},
    parser::{Expr, ExprKind, NamedValue, Parsed, Statement, StatementKind},
};

pub(super) enum Action<'a> {
    Help(Option<Token<'a>>),
    Source(Token<'a>),
    Load {
        source: Token<'a>,
        file: String,
        at: Position,
        replace: bool,
    },
    Graph {
        graph: Box<Graph>,
        at: Position,
        replace: bool,
    },
    Plot {
        graph: Token<'a>,
        x: Token<'a>,
        y: Token<'a>,
        replace: bool,
    },
    Export {
        graph: Token<'a>,
        file: String,
        at: Position,
    },
}

fn word<'a>(expr: &Expr<'a>) -> Option<Token<'a>> {
    match &expr.kind {
        ExprKind::Ref(path) if path.len() == 1 => Some(path[0]),
        _ => None,
    }
}

fn literal<'a>(expr: &Expr<'a>, kind: TokenKind) -> Option<&'a str> {
    match expr.kind {
        ExprKind::Literal(token) if token.kind == kind => Some(token.text),
        _ => None,
    }
}

fn file_name(expr: &Expr<'_>) -> Option<String> {
    let text = literal(expr, TokenKind::String)?;
    let file = text[1..text.len() - 1].replace("\"\"", "\"");
    if matches!(file.as_str(), "" | "." | "..") || file.contains(['/', '\\', ':', '\0', '*', '?']) {
        return None;
    }
    Some(file)
}

fn unsupported(at: Position, feature: &str) -> RunError {
    RunError::new("E5011", at, format!("this build cannot run {feature}"))
}

pub(super) fn prepare<'a>(
    file: &Parsed<'a>,
    statement: &Statement<'a>,
) -> Result<Action<'a>, RunError> {
    let StatementKind::Command {
        name,
        args,
        options,
    } = &statement.kind
    else {
        return Err(unsupported(statement.start, "this statement"));
    };
    let spec = check_arguments(file, *name, args, options)
        .map_err(|error| RunError::new(error.code, error.at, error.message))?;
    let form = || unsupported(name.start, name.text);
    if !spec.matches_prefixes(args) {
        return Err(form());
    }
    let has = |key: &str| options.iter().any(|o| o.name.text == key);
    let inputs: Vec<_> = args.iter().map(|arg| &file[arg.value]).collect();
    let read_options = || supported_options(file, *name, spec, options);
    let action = match (name.text, inputs.as_slice()) {
        ("help", []) => Action::Help(None),
        ("help", [topic]) => Action::Help(Some(word(topic).ok_or_else(form)?)),
        ("source", [source]) => Action::Source(word(source).ok_or_else(form)?),
        ("load", [path]) => {
            let file = file_name(path).ok_or_else(form)?;
            let opts = read_options()?;
            Action::Load {
                source: opts.source.ok_or_else(form)?,
                file,
                at: path.start,
                replace: opts.replace,
            }
        }
        ("graph", [graph]) if has("width") && has("height") => {
            let name = word(graph).ok_or_else(form)?;
            let opts = read_options()?;
            let graph = Graph::new(
                name.text,
                opts.width.ok_or_else(form)?,
                opts.height.ok_or_else(form)?,
            )
            .map_err(|e| RunError::graph(name.start, e))?;
            Action::Graph {
                graph: Box::new(graph),
                at: name.start,
                replace: opts.replace,
            }
        }
        ("plot", [graph, y, x]) => Action::Plot {
            graph: word(graph).ok_or_else(form)?,
            y: word(y).ok_or_else(form)?,
            x: word(x).ok_or_else(form)?,
            replace: read_options()?.replace,
        },
        ("export", [graph, path]) => {
            let graph = word(graph).ok_or_else(form)?;
            let file = file_name(path)
                .filter(|f| f.ends_with(".svg"))
                .ok_or_else(form)?;
            read_options()?;
            Action::Export {
                graph,
                file,
                at: path.start,
            }
        }
        _ => return Err(form()),
    };
    Ok(action)
}

#[derive(Default)]
struct Options<'a> {
    source: Option<Token<'a>>,
    width: Option<&'a str>,
    height: Option<&'a str>,
    replace: bool,
}

fn supported_options<'a>(
    file: &Parsed<'a>,
    name: Token<'a>,
    spec: &Command,
    options: &[NamedValue<'a>],
) -> Result<Options<'a>, RunError> {
    let mut result = Options {
        replace: spec.default("replace") == Some("true"),
        ..Options::default()
    };
    let mut style = spec.default("style");
    for option in options {
        let expr = &file[option.value];
        let invalid = || unsupported(option.name.start, option.name.text);
        match (name.text, option.name.text) {
            ("load" | "graph" | "plot", "replace") => {
                result.replace = literal(expr, TokenKind::Word).ok_or_else(invalid)? == "true";
            }
            ("load", "from") => result.source = Some(word(expr).ok_or_else(invalid)?),
            ("load", "format") if word(expr).is_some_and(|t| t.text == "csv") => {}
            ("load", "header")
                if literal(expr, TokenKind::Number)
                    .is_some_and(|s| s.parse::<f64>() == Ok(1.0)) => {}
            ("graph", "width") => {
                result.width = Some(literal(expr, TokenKind::Length).ok_or_else(invalid)?)
            }
            ("graph", "height") => {
                result.height = Some(literal(expr, TokenKind::Length).ok_or_else(invalid)?)
            }
            ("plot", "style") if word(expr).is_some_and(|t| t.text == "line") => {
                style = Some("line")
            }
            _ => return Err(invalid()),
        }
    }
    if name.text == "plot" && style != Some("line") {
        return Err(unsupported(name.start, name.text));
    }
    Ok(result)
}
