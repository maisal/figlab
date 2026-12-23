//! Decode the cells of a recorded paste. This does not change the lexer.

use super::*;
use figlab_core::data::{Samples, TEXT_SLOT};

fn visit(s: &str, mut emit: impl FnMut(char)) -> Result<(), ()> {
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        emit(if ch == '\\' {
            match chars.next() {
                Some('\\') => '\\',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                _ => return Err(()),
            }
        } else {
            ch
        });
    }
    Ok(())
}

pub(super) fn decode(
    name: Token<'_>,
    at: Position,
    input: &Data,
    budget: usize,
) -> Result<Data, RunError> {
    let Samples::Text(cells) = input.samples() else {
        return Err(RunError::new("E4004", at, "expected a string vector"));
    };
    let full = || memory(name);
    let mut remaining = budget
        .checked_sub(cells.len().saturating_mul(TEXT_SLOT))
        .ok_or_else(full)?;
    let mut result = Vec::new();
    result.try_reserve_exact(cells.len()).map_err(|_| full())?;
    for cell in cells {
        let Some(raw) = cell.as_deref().filter(|v| *v != r"\N") else {
            result.push(None);
            continue;
        };
        // Measure UTF-8 after decoding. A bad escape must never publish a prefix.
        let mut size = 0;
        visit(raw, |ch| size += ch.len_utf8())
            .map_err(|_| wrong(name, "invalid escape in a text cell"))?;
        remaining = remaining.checked_sub(size).ok_or_else(full)?;
        let mut value = String::new();
        value.try_reserve_exact(size).map_err(|_| full())?;
        visit(raw, |ch| value.push(ch)).expect("validated cell");
        result.push(Some(value));
    }
    Data::new(input.shape(), Samples::Text(result)).map_err(|_| full())
}

#[cfg(test)]
mod tests {
    use super::*;
    use figlab_lang::lexer::TokenKind;

    #[test]
    fn check_the_decoded_size_and_reject_incomplete_or_unknown_escapes() {
        let at = Position { line: 1, column: 3 };
        let name = Token {
            text: "textcells",
            start: at,
            kind: TokenKind::Word,
        };
        let input = Data::new(
            Shape::Vector(3),
            Samples::Text(vec![None, Some(r"\N".into()), Some(r"Å\n".into())]),
        )
        .unwrap();
        let size = 3 * TEXT_SLOT + 3;
        assert!(matches!(
            decode(name, at, &input, size - 1),
            Err(RunError { code: "E5011", .. })
        ));
        assert_eq!(
            decode(name, at, &input, size).unwrap().samples(),
            &Samples::Text(vec![None, None, Some("Å\n".into())])
        );
        for invalid in [r"a\", r"\x", r"a\N"] {
            assert!(visit(invalid, |_| {}).is_err());
        }
    }
}
