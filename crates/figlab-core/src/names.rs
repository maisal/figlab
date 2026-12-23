//! Names shared by the array store and the command language (language.md 2.3).

/// A failed name check. The caller supplies the source position.
#[derive(Debug, PartialEq, Eq)]
pub enum NameError {
    /// A path component exceeds 255 characters.
    TooLong(String),
    /// No entry has the requested path.
    Undefined(String),
    /// An entry exists, but has the wrong kind.
    KindConflict {
        /// Requested path.
        name: String,
        /// Existing kind.
        kind: &'static str,
    },
    /// A name would differ from another only in case.
    CaseConflict {
        /// Requested name.
        name: String,
        /// Existing name.
        other: String,
    },
    /// A reserved word or command name.
    Reserved(String),
    /// A plot needs a one-dimensional binary64 or date-time array.
    NotColumn(String),
    /// Creation would overwrite an entry.
    Duplicate(String),
    /// The text does not form a name.
    Invalid(String),
}

impl NameError {
    /// Diagnostic identifier in spec/errors.json.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TooLong(_) => "E1008",
            Self::Undefined(_) => "E3001",
            Self::KindConflict { .. } => "E3002",
            Self::CaseConflict { .. } => "E3003",
            Self::Reserved(_) => "E3004",
            Self::NotColumn(_) => "E4004",
            Self::Duplicate(_) => "E3008",
            Self::Invalid(_) => "E5006",
        }
    }
}

/// Test an exact spelling against language.md 2.4.
pub fn is_reserved(name: &str) -> bool {
    matches!(
        name,
        "let"
            | "array"
            | "for"
            | "in"
            | "do"
            | "end"
            | "fn"
            | "if"
            | "then"
            | "else"
            | "and"
            | "or"
            | "not"
            | "vs"
            | "true"
            | "false"
            | "nan"
            | "inf"
            | "pi"
            | "root"
    )
}

const COMMANDS: &[&str] = &[
    "mkdir", "cd", "rm", "mv", "source", "load", "setcoord", "setunit", "note", "graph", "plot",
    "image", "colorbar", "unplot", "style", "axis", "legend", "export", "fit", "help",
];

/// Test an exact spelling against the commands in spec/commands.json.
pub fn is_command(name: &str) -> bool {
    COMMANDS.contains(&name)
}

/// Check a single local name, such as a CSV column header.
pub fn validate_name(name: &str) -> Result<(), NameError> {
    let mut bytes = name.bytes();
    if !bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        || !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(NameError::Invalid(name.into()));
    }
    if name.len() > 255 {
        return Err(NameError::TooLong(name.into()));
    }
    if is_reserved(name) || is_command(name) {
        return Err(NameError::Reserved(name.into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_names_match_the_language_table() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../../spec/commands.json")).unwrap();
        let mut names: Vec<_> = table["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["kind"] == "command")
            .map(|entry| entry["name"].as_str().unwrap())
            .collect();
        let mut expected = COMMANDS.to_vec();
        names.sort_unstable();
        expected.sort_unstable();
        assert_eq!(names, expected);
    }

    #[test]
    fn names_have_ascii_syntax_and_a_per_component_limit() {
        for name in ["", "1a", "_a", "a.b", "a ", "a-b", "é"] {
            assert_eq!(validate_name(name).unwrap_err().code(), "E5006");
        }
        for name in ["root", "if", "let", "plot", "fit", "source"] {
            assert_eq!(validate_name(name).unwrap_err().code(), "E3004");
        }
        for name in ["a_2", "area", "Plot", "ROOT", &"a".repeat(255)] {
            validate_name(name).unwrap();
        }
        assert_eq!(validate_name(&"a".repeat(256)).unwrap_err().code(), "E1008");
    }
}
