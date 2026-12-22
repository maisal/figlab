//! Tree shape, recovery and resource bounds for the command parser.

use figlab_lang::lexer::{Position, TokenKind};
use figlab_lang::parser::{ExprId, ExprKind, FileKind, Parsed, StatementKind, parse};

fn command(source: &str) -> Parsed<'_> {
    let file = parse(FileKind::Command, source.as_bytes());
    assert_eq!(file.errors, [], "{source}");
    file
}

fn shape(file: &Parsed<'_>, id: ExprId) -> String {
    match &file[id].kind {
        ExprKind::Literal(token) => token.text.to_string(),
        ExprKind::Ref(path) => path[0].text.to_string(),
        ExprKind::Binary { left, op, right } => format!(
            "({} {} {})",
            shape(file, *left),
            op.text,
            shape(file, *right)
        ),
        ExprKind::Unary { op, value } => format!("({} {})", op.text, shape(file, *value)),
        other => panic!("unexpected node {other:?}"),
    }
}

#[test]
fn operator_precedence_and_associativity() {
    for (source, expected) in [
        ("-2^2", "(- (2 ^ 2))"),
        ("2^3^2", "(2 ^ (3 ^ 2))"),
        ("-2^-3^2", "(- (2 ^ (- (3 ^ 2))))"),
        ("a*b/c+d-e", "((((a * b) / c) + d) - e)"),
        (
            "not a+b*c>d and not not z",
            "((not ((a + (b * c)) > d)) and (not (not z)))",
        ),
        (
            "a>b and c<d and e==f",
            "(((a > b) and (c < d)) and (e == f))",
        ),
    ] {
        let file = command(source);
        let StatementKind::Evaluate(value) = file.statements[0].kind else {
            panic!()
        };
        assert_eq!(shape(&file, value), expected);
    }
}

#[test]
fn command_words_are_names_after_the_first_token() {
    let file = command("help fit\nplot fig1 root.folder.y vs x style=line replace=false");
    let StatementKind::Command { args, .. } = &file.statements[0].kind else {
        panic!()
    };
    assert!(matches!(&file[args[0].value].kind, ExprKind::Ref(path) if path[0].text == "fit"));
    let StatementKind::Command {
        name,
        args,
        options,
    } = &file.statements[1].kind
    else {
        panic!()
    };
    assert_eq!(name.text, "plot");
    assert_eq!(args[2].vs.unwrap().text, "vs");
    assert!(matches!(&file[args[1].value].kind, ExprKind::Ref(path) if path.len() == 3));
    assert_eq!(options[0].name.text, "style");
    assert!(matches!(file[options[1].value].kind, ExprKind::Literal(t) if t.text == "false"));
}

#[test]
fn option_boundaries_lists_records_and_calls() {
    let file =
        command("fit y points=10.. into=out init=(a=1,b=[2,3pt],c=[]) width=(f(1, scale=2))");
    let StatementKind::Command { options, .. } = &file.statements[0].kind else {
        panic!()
    };
    assert_eq!(options.len(), 4);
    assert!(matches!(
        file[options[0].value].kind,
        ExprKind::Range {
            first: Some(_),
            last: None
        }
    ));
    assert_eq!(options[1].name.text, "into");
    let ExprKind::Record(fields) = &file[options[2].value].kind else {
        panic!()
    };
    let ExprKind::List(items) = &file[fields[1].value].kind else {
        panic!()
    };
    assert!(matches!(file[items[1]].kind, ExprKind::Literal(t) if t.kind == TokenKind::Length));
    assert!(matches!(&file[fields[2].value].kind, ExprKind::List(list) if list.is_empty()));
    let ExprKind::Group(id) = file[options[3].value].kind else {
        panic!()
    };
    assert!(matches!(&file[id].kind, ExprKind::Call { args, named, .. }
        if args.len() == 1 && named[0].name.text == "scale"));
}

#[test]
fn array_and_index_coordinate_distinctions() {
    let file = command("m[x,y=0..,z=..9,..] += [1,2][0]");
    let StatementKind::Assign { target, op, value } = file.statements[0].kind else {
        panic!()
    };
    assert_eq!(op.text, "+=");
    let ExprKind::Index { selections, .. } = &file[target].kind else {
        panic!()
    };
    assert_eq!(selections[0].coordinate, None);
    assert_eq!(selections[1].coordinate.unwrap().text, "y");
    assert!(matches!(
        file[selections[2].value].kind,
        ExprKind::Range {
            first: None,
            last: Some(_)
        }
    ));
    assert!(matches!(
        file[selections[3].value].kind,
        ExprKind::Range {
            first: None,
            last: None
        }
    ));
    let ExprKind::Index { base, .. } = file[value].kind else {
        panic!()
    };
    assert!(matches!(file[base].kind, ExprKind::Array(_)));
}

#[test]
fn function_file_retains_parameters_and_documentation() {
    let file = parse(
        FileKind::Function,
        b"/// Ratio\nfn ratio(a, b | k) =\n    if b == 0 then nan else a/b*k",
    );
    assert_eq!(file.errors, []);
    let StatementKind::Function {
        inputs,
        parameters,
        body,
        documentation,
        ..
    } = &file.statements[0].kind
    else {
        panic!()
    };
    assert_eq!(documentation[0].1, "/// Ratio");
    assert_eq!(inputs.len(), 2);
    assert_eq!(parameters[0].text, "k");
    assert!(matches!(file[*body].kind, ExprKind::Conditional { .. }));
    assert_eq!(file[*body].start, Position { line: 3, column: 5 });
}

#[test]
fn nested_blocks_recover_one_error_per_statement() {
    let file = parse(FileKind::Command, b"for i in 1..2 do\n    let = @\n    for j in [1] do\n        x = .2 +\n        y = missing\n    end\n    for k in ..1 do\n        z = 1 +   // incomplete\n    end\nend\nhelp");
    let positions: Vec<_> = file
        .errors
        .iter()
        .map(|error| (error.code, error.at.line, error.at.column))
        .collect();
    assert_eq!(
        positions,
        [
            ("E2001", 2, 9),
            ("E1005", 4, 13),
            ("E2011", 7, 14),
            ("E2001", 8, 16)
        ]
    );
    assert_eq!(file.statements.len(), 2);
    let StatementKind::For { body, .. } = &file.statements[0].kind else {
        panic!()
    };
    assert_eq!(body.len(), 1);
    let StatementKind::For { body, .. } = &body[0].kind else {
        panic!()
    };
    assert_eq!(body[0].start.line, 5);
    assert_eq!(file.statements[1].start.line, 11);
}

#[test]
fn malformed_input_recovers_on_the_next_statement() {
    for (source, code) in [
        ("(a) = 1", "E2002"),
        ("(a+b)[1] = 2", "E2002"),
        ("m[0,y=5] += 1", "E2003"),
        ("x = 1 + not a", "E2001"),
        ("x = a + if b then c else d", "E2006"),
        ("a[what=1]", "E2001"),
        ("a[0][0]", "E2001"),
        ("x = []", "E2001"),
        ("x = 1..2", "E2001"),
        ("plot y size=3pt ..", "E2007"),
        ("plot fig1 y size= color=blue", "E2001"),
        ("x = f(1, scale=2, 3)", "E2008"),
        ("x = f(scale=2,)", "E2001"),
        ("plot y style=line)", "E2001"),
        ("plot fig1 y x=1 y", "E2007"),
        ("x = f(3pt)", "E2013"),
    ] {
        let source = format!("{source}\nhelp");
        let file = parse(FileKind::Command, source.as_bytes());
        assert_eq!(file.errors.len(), 1, "{source}");
        assert_eq!(file.errors[0].code, code, "{source}");
        assert_eq!(file.statements[0].start.line, 2);
    }
}

#[test]
fn long_chains_are_iterative_and_nesting_is_bounded() {
    let chain = format!("{}{}1", "-".repeat(10_000), "1^".repeat(10_000));
    command(&chain);
    let near = format!("{}0{}", "(".repeat(127), ")".repeat(127));
    command(&near);
    command(&format!("{}x{}", "f(k=".repeat(127), ")".repeat(127)));
    command(&format!("{}0{}", "a[x=".repeat(127), "]".repeat(127)));
    let deep = format!("({near})\nhelp");
    let file = parse(FileKind::Command, deep.as_bytes());
    assert_eq!(file.errors[0].code, "E2001");
    assert_eq!(file.statements[0].start.line, 2);
}

#[test]
fn parent_arguments_are_checked_after_parsing() {
    let file = command("cd ..\nhelp ..");
    assert_eq!(file.statements.len(), 2);
    for statement in &file.statements {
        let StatementKind::Command { args, .. } = &statement.kind else {
            panic!();
        };
        assert!(matches!(file[args[0].value].kind, ExprKind::Parent));
    }
}

#[test]
fn flat_conditionals_fold_from_the_last_else() {
    let source = format!("{}7", "if x then 1 else ".repeat(10_000));
    let file = command(&source);
    let StatementKind::Evaluate(mut id) = file.statements[0].kind else {
        panic!();
    };
    for i in 0..10_000 {
        let ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } = file[id].kind
        else {
            panic!();
        };
        assert_eq!(file[id].start.column, i * "if x then 1 else ".len() + 1);
        assert_eq!(shape(&file, condition), "x");
        assert_eq!(shape(&file, then_value), "1");
        id = else_value;
    }
    assert_eq!(shape(&file, id), "7");
}

#[test]
fn for_depth_is_bounded_before_formatting_and_drop() {
    let mut source = String::new();
    for i in 0..129 {
        source.push_str(&"    ".repeat(i));
        source.push_str("for i in 1..2 do\n");
    }
    for i in (0..129).rev() {
        source.push_str(&"    ".repeat(i));
        source.push_str("end\n");
    }
    source.push_str("help");
    let file = parse(FileKind::Command, source.as_bytes());
    assert_eq!(file.errors.len(), 1);
    assert_eq!(file.errors[0].code, "E2001");
    assert_eq!(
        file.errors[0].at,
        Position {
            line: 129,
            column: 513
        }
    );
    assert_eq!(file.statements[1].start.line, 259);
    let mut statements = &file.statements[..1];
    for _ in 0..128 {
        let StatementKind::For { body, .. } = &statements[0].kind else {
            panic!();
        };
        statements = body;
    }
    assert!(statements.is_empty());
    assert!(!format!("{:?}", file.statements).is_empty());

    // Malformed headers at the same indentation must not bypass the limit.
    let bad = format!(
        "{}{}help",
        "for i in 1..2 do\n".repeat(10_000),
        "end\n".repeat(10_000)
    );
    let file = parse(FileKind::Command, bad.as_bytes());
    assert_eq!(file.errors.len(), 9_999);
    assert!(file.errors.iter().all(|error| error.code == "E1001"));
    assert_eq!(file.statements[1].start.line, 20_001);
}
