use crate::lexer::{Diagnostic, Position, Token};

/// Syntax tree and diagnostics for one file. Tokens borrow the original bytes.
#[derive(Debug, Default)]
pub struct Parsed<'a> {
    /// Top-level statements recovered from the file.
    pub statements: Vec<Statement<'a>>,
    /// Lexical, block and syntax errors in source order.
    pub errors: Vec<Diagnostic>,
    // Avoid a recursive drop even for a long left-associative expression.
    pub(super) expressions: Vec<Expr<'a>>,
}

/// An expression in the same file. Index the parse result with this ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExprId(pub(super) usize);

impl<'a> std::ops::Index<ExprId> for Parsed<'a> {
    type Output = Expr<'a>;

    fn index(&self, id: ExprId) -> &Self::Output {
        &self.expressions[id.0]
    }
}

/// A command file statement or a function definition.
#[derive(Debug)]
pub struct Statement<'a> {
    /// Physical position of the first token.
    pub start: Position,
    /// The statement and its operands.
    pub kind: StatementKind<'a>,
}

/// Statement forms in language.md Section 3.
#[derive(Debug)]
pub enum StatementKind<'a> {
    /// Define a variable or array.
    Define {
        /// The defining keyword.
        keyword: Token<'a>,
        /// Components in path order.
        target: Vec<Token<'a>>,
        /// Initial value.
        value: ExprId,
    },
    /// Assign to a reference or a selection from it.
    Assign {
        /// The left side.
        target: ExprId,
        /// Assignment operator.
        op: Token<'a>,
        /// The right side.
        value: ExprId,
    },
    /// Show the result of an expression.
    Evaluate(ExprId),
    /// A command with its positional arguments followed by options.
    Command {
        /// The command name.
        name: Token<'a>,
        /// Arguments in source order.
        args: Vec<Argument<'a>>,
        /// Options in source order, including any duplicates.
        options: Vec<NamedValue<'a>>,
    },
    /// A loop and its nested statements.
    For {
        /// Loop variable.
        variable: Token<'a>,
        /// A range or an expression.
        iterable: ExprId,
        /// All statements up to the matching closing delimiter.
        body: Vec<Statement<'a>>,
        /// Physical line of the matching `end`, even if body statements failed to parse.
        end_line: usize,
    },
    /// A definition from a function file.
    Function {
        /// Function name.
        name: Token<'a>,
        /// Arguments before the vertical bar.
        inputs: Vec<Token<'a>>,
        /// Arguments after the vertical bar.
        parameters: Vec<Token<'a>>,
        /// Expression after the equals sign.
        body: ExprId,
        /// Adjacent documentation lines from the lexer.
        documentation: Vec<(Position, &'a str)>,
    },
}

/// A positional command argument.
#[derive(Debug)]
pub struct Argument<'a> {
    /// The optional prefix on the x target of a plot or fit.
    pub vs: Option<Token<'a>>,
    /// The argument, including parentheses around a computed value.
    pub value: ExprId,
}

/// A named call argument, command option or record field.
#[derive(Debug)]
pub struct NamedValue<'a> {
    /// The key before the equals sign.
    pub name: Token<'a>,
    /// The value after it.
    pub value: ExprId,
}

/// A selection along one dimension.
#[derive(Debug)]
pub struct Selection<'a> {
    /// A coordinate name for a coordinate selection, absent for point indices.
    pub coordinate: Option<Token<'a>>,
    /// A range or a single point.
    pub value: ExprId,
}

/// An expression, argument or option value.
#[derive(Debug)]
pub struct Expr<'a> {
    /// Physical position of its first token.
    pub start: Position,
    /// The expression and its operands.
    pub kind: ExprKind<'a>,
}

/// The nodes of an expression tree.
#[derive(Debug)]
pub enum ExprKind<'a> {
    /// A literal in its original spelling.
    Literal(Token<'a>),
    /// A name or path, including the root component if present.
    Ref(Vec<Token<'a>>),
    /// The parent folder argument. Only `cd` accepts it at command checking.
    Parent,
    /// Parenthesized expression.
    Group(ExprId),
    /// A signed number or a logical negation.
    Unary {
        /// Minus or logical negation.
        op: Token<'a>,
        /// Operand.
        value: ExprId,
    },
    /// A binary operation.
    Binary {
        /// Left operand.
        left: ExprId,
        /// Operator.
        op: Token<'a>,
        /// Right operand.
        right: ExprId,
    },
    /// An if expression.
    Conditional {
        /// Test expression.
        condition: ExprId,
        /// Value when true.
        then_value: ExprId,
        /// Value when false.
        else_value: ExprId,
    },
    /// A function call.
    Call {
        /// Function name.
        name: Token<'a>,
        /// Positional arguments.
        args: Vec<ExprId>,
        /// Named arguments.
        named: Vec<NamedValue<'a>>,
    },
    /// An indexed value.
    Index {
        /// The indexed expression.
        base: ExprId,
        /// One entry per dimension.
        selections: Vec<Selection<'a>>,
    },
    /// Inclusive range, with optional bounds.
    Range {
        /// Lower bound.
        first: Option<ExprId>,
        /// Upper bound.
        last: Option<ExprId>,
    },
    /// Expression array literal.
    Array(Vec<ExprId>),
    /// List of option values.
    List(Vec<ExprId>),
    /// Record of option values.
    Record(Vec<NamedValue<'a>>),
}
