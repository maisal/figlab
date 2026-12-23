//! Narrow the checked command to a supported form before looking up names.

use crate::{RunError, bars, eval, imports::Plan};
use figlab_core::names::validate_name;
use figlab_graph::{Color, Graph, GraphError};
use figlab_io::{
    detect::{Decimal, Encoding, Separator},
    load::{Format, Options as LoadOptions},
};
use figlab_lang::{
    checker::{Command, check_arguments, named_color},
    lexer::{Position, Token, TokenKind},
    parser::{Expr, ExprKind, NamedValue, Parsed, Statement, StatementKind},
};

mod axis;

pub(super) struct Column<'a> {
    pub path: String,
    pub parts: &'a [Token<'a>],
}

fn column<'a>(expr: &'a Expr<'a>) -> Option<Column<'a>> {
    let ExprKind::Ref(parts) = &expr.kind else {
        return None;
    };
    Some(Column {
        path: eval::path(parts),
        parts,
    })
}

pub(super) enum Action<'a> {
    ChangeFolder(String, Position),
    Help(Option<Token<'a>>),
    Source(Token<'a>),
    Load {
        source: Token<'a>,
        plan: Box<Plan>,
    },
    Graph {
        graph: Box<Graph>,
        at: Position,
        replace: bool,
    },
    Plot {
        graph: Token<'a>,
        x: Column<'a>,
        y: Column<'a>,
        trace: (String, Position),
        color: Color,
        replace: bool,
    },
    Bars {
        graph: Token<'a>,
        plot: Box<bars::Plot<'a>>,
    },
    Unplot {
        graph: Token<'a>,
        trace: Token<'a>,
    },
    Axis {
        graph: Token<'a>,
        edit: Box<axis::Axis>,
    },
    Overlay {
        graph: Token<'a>,
        trace: Token<'a>,
        folder: Option<figlab_graph::ArrayPath>,
        at: Position,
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

fn string(expr: &Expr<'_>) -> Option<String> {
    let text = literal(expr, TokenKind::String)?;
    Some(text[1..text.len() - 1].replace("\"\"", "\""))
}

fn file_name(expr: &Expr<'_>) -> Option<String> {
    let file = string(expr)?;
    if matches!(file.as_str(), "" | "." | "..") || file.contains(['/', '\\', ':', '\0', '?']) {
        return None;
    }
    Some(file)
}

fn unsupported(at: Position, feature: &str) -> RunError {
    RunError::new("E5011", at, format!("this build cannot run {feature}"))
}

pub(super) fn prepare<'a>(
    file: &'a Parsed<'a>,
    statement: &'a Statement<'a>,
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
        ("cd", [path]) => {
            let name = match &path.kind {
                ExprKind::Parent => "..".to_string(),
                ExprKind::Ref(parts) => eval::path(parts),
                _ => return Err(form()),
            };
            Action::ChangeFolder(name, path.start)
        }
        ("help", []) => Action::Help(None),
        ("help", [topic]) => Action::Help(Some(word(topic).ok_or_else(form)?)),
        ("source", [source]) => Action::Source(word(source).ok_or_else(form)?),
        ("load", [path]) => load(file, path, options, file_name(path).ok_or_else(form)?)?,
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
        ("plot", [graph, y, rest @ ..]) if rest.len() == 1 || has("barmode") => {
            let graph = word(graph).ok_or_else(form)?;
            let y = column(y).ok_or_else(form)?;
            let x = match rest {
                [] => None,
                [x] => Some(column(x).ok_or_else(form)?),
                _ => return Err(form()),
            };
            let opts = read_options()?;
            let trace = opts.trace.unwrap_or_else(|| {
                let leaf = y.parts.last().expect("a reference includes a name");
                (leaf.text.to_owned(), leaf.start)
            });
            let color = opts.color.unwrap_or(Color::BLACK);
            let replace = opts.replace;
            if let Some(style_at) = opts.bars {
                let kind = match opts.mode.map_or("group", |mode| mode.text) {
                    "group" => bars::Kind::Group,
                    "stack" => bars::Kind::Stack,
                    "count" => bars::Kind::Count,
                    "histogram" => bars::Kind::Histogram(opts.bins.ok_or_else(form)?),
                    _ => return Err(form()),
                };
                let (input, values) = match (kind.counts(), x) {
                    (true, None) => (y, None),
                    (false, Some(x)) => (x, Some(y)),
                    _ => return Err(form()),
                };
                Action::Bars {
                    graph,
                    plot: Box::new(bars::Plot {
                        kind,
                        input,
                        values,
                        trace,
                        color,
                        replace,
                        style_at,
                        mode_at: opts.mode.map_or(style_at, |mode| mode.start),
                    }),
                }
            } else {
                Action::Plot {
                    graph,
                    y,
                    x: x.ok_or_else(form)?,
                    trace,
                    color,
                    replace,
                }
            }
        }
        ("unplot", [graph, trace]) => Action::Unplot {
            graph: word(graph).ok_or_else(form)?,
            trace: word(trace).ok_or_else(form)?,
        },
        ("axis", [graph, position]) => Action::Axis {
            graph: word(graph).ok_or_else(form)?,
            edit: Box::new(axis::prepare(
                file,
                word(position).ok_or_else(form)?,
                options,
            )?),
        },
        ("style", [graph, trace]) if has("overlay") => {
            let graph = word(graph).ok_or_else(form)?;
            let trace = word(trace).ok_or_else(form)?;
            let mut binding = None;
            for option in options {
                let key = option.name;
                let value = &file[option.value];
                let invalid = || unsupported(key.start, key.text);
                if key.text != "overlay" {
                    return Err(invalid());
                }
                let path = string(value).ok_or_else(invalid)?;
                let folder = if path.is_empty() {
                    None
                } else {
                    Some(
                        path.try_into()
                            .map_err(|e| RunError::graph(value.start, e))?,
                    )
                };
                binding = Some(Action::Overlay {
                    graph,
                    trace,
                    folder,
                    at: value.start,
                });
            }
            binding.ok_or_else(form)?
        }
        ("export", [graph, path]) => {
            let graph = word(graph).ok_or_else(form)?;
            let file = file_name(path)
                .filter(|f| !f.contains('*') && f.ends_with(".svg"))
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

fn load<'a>(
    file: &Parsed<'a>,
    path: &Expr<'a>,
    options: &[NamedValue<'a>],
    pattern: String,
) -> Result<Action<'a>, RunError> {
    let mut source = None;
    let mut into = None;
    let mut replace = false;
    let mut read = LoadOptions::default();
    for option in options {
        let expr = &file[option.value];
        let invalid = || unsupported(option.name.start, option.name.text);
        let keyword = || word(expr).map(|t| t.text).ok_or_else(invalid);
        let count = || {
            literal(expr, TokenKind::Number)
                .and_then(|s| s.parse::<f64>().ok())
                .map(|n| n as u32)
                .ok_or_else(invalid)
        };
        match option.name.text {
            "from" => source = Some(word(expr).ok_or_else(invalid)?),
            "format" => {
                read.format = Some(match keyword()? {
                    "csv" => Format::Csv,
                    "npy" => Format::Npy,
                    _ => return Err(invalid()),
                })
            }
            "layout" => read.matrix = keyword()? == "matrix",
            "header" => read.text.header = Some(count()? as u8),
            "skip" => read.text.skip = Some(count()? as usize),
            "sep" => {
                read.text.sep = Some(match keyword()? {
                    "comma" => Separator::Comma,
                    "tab" => Separator::Tab,
                    "semicolon" => Separator::Semicolon,
                    "whitespace" => Separator::Whitespace,
                    _ => return Err(invalid()),
                })
            }
            "decimal" => {
                read.text.decimal = Some(match keyword()? {
                    "comma" => Decimal::Comma,
                    "point" => Decimal::Point,
                    _ => return Err(invalid()),
                })
            }
            "encoding" => {
                read.text.encoding = Some(match keyword()? {
                    "utf8" => Encoding::Utf8,
                    "shift_jis" => Encoding::ShiftJis,
                    _ => return Err(invalid()),
                })
            }
            "comment" => read.text.comment = Some(string(expr).ok_or_else(invalid)?),
            "missing" | "names" => {
                let ExprKind::List(items) = &expr.kind else {
                    return Err(invalid());
                };
                if option.name.text == "names" {
                    read.names = Some(
                        items
                            .iter()
                            .map(|id| {
                                word(&file[*id])
                                    .map(|t| t.text.to_owned())
                                    .ok_or_else(invalid)
                            })
                            .collect::<Result<_, _>>()?,
                    );
                } else {
                    read.text.missing = Some(
                        items
                            .iter()
                            .map(|id| string(&file[*id]).ok_or_else(invalid))
                            .collect::<Result<_, _>>()?,
                    );
                }
            }
            "into" => {
                let ExprKind::Ref(parts) = &expr.kind else {
                    return Err(invalid());
                };
                into = Some(parts.iter().map(|t| t.text).collect::<Vec<_>>().join("."));
            }
            "replace" => replace = literal(expr, TokenKind::Word).ok_or_else(invalid)? == "true",
            _ => return Err(invalid()),
        }
    }
    Ok(Action::Load {
        source: source.ok_or_else(|| unsupported(path.start, "load"))?,
        plan: Box::new(Plan {
            pattern,
            at: path.start,
            into,
            replace,
            read,
        }),
    })
}

#[derive(Default)]
struct Options<'a> {
    trace: Option<(String, Position)>,
    color: Option<Color>,
    bars: Option<Position>,
    mode: Option<Token<'a>>,
    bins: Option<u32>,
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
            ("graph" | "plot", "replace") => {
                result.replace = literal(expr, TokenKind::Word).ok_or_else(invalid)? == "true";
            }
            ("graph", "width") => {
                result.width = Some(literal(expr, TokenKind::Length).ok_or_else(invalid)?)
            }
            ("graph", "height") => {
                result.height = Some(literal(expr, TokenKind::Length).ok_or_else(invalid)?)
            }
            ("plot", "as") => {
                let id = string(expr).ok_or_else(invalid)?;
                if validate_name(&id).is_err() {
                    return Err(RunError::graph(expr.start, GraphError::InvalidName(id)));
                }
                result.trace = Some((id, expr.start));
            }
            ("plot", "color") => {
                let rgb = literal(expr, TokenKind::Color)
                    .or_else(|| word(expr).and_then(|token| named_color(token.text)))
                    .ok_or_else(invalid)?;
                result.color =
                    Some(Color::try_from(rgb.to_ascii_lowercase()).map_err(|_| invalid())?);
            }
            ("plot", "style") => {
                let value = word(expr).ok_or_else(invalid)?;
                match value.text {
                    "line" => style = Some("line"),
                    "bars" => result.bars = Some(value.start),
                    _ => return Err(invalid()),
                }
            }
            ("plot", "barmode") => result.mode = Some(word(expr).ok_or_else(invalid)?),
            ("plot", "bins") => {
                result.bins = Some(
                    literal(expr, TokenKind::Number)
                        .and_then(|s| s.parse::<f64>().ok())
                        .ok_or_else(invalid)? as u32,
                )
            }
            _ => return Err(invalid()),
        }
    }
    if name.text == "plot" && style != Some("line") {
        return Err(unsupported(name.start, name.text));
    }
    Ok(result)
}
