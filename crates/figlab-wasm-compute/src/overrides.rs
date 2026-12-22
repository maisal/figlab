//! Check the import panel's JSON before passing typed choices to the reader.

use figlab_io::detect::{Decimal, Encoding, Overrides, Separator};
use serde_json::Value;

pub(super) fn parse(text: &str) -> Result<Overrides, &'static str> {
    // Leave space for owned JSON values, strings and the marker set.
    if text.len() > 2_000_000_000 / 128 {
        return Err("import options exceed the memory budget");
    }
    let Value::Object(fields) = serde_json::from_str(text).map_err(|_| "invalid import options")?
    else {
        return Err("expected an object with import options");
    };
    let mut options = Overrides::default();
    for (key, value) in fields {
        match key.as_str() {
            "encoding" => {
                options.encoding = match value.as_str() {
                    Some("utf8") => Some(Encoding::Utf8),
                    Some("shift_jis") => Some(Encoding::ShiftJis),
                    _ if value.is_null() => None,
                    _ => return Err("invalid encoding"),
                }
            }
            "sep" => {
                options.sep = match value.as_str() {
                    Some("comma") => Some(Separator::Comma),
                    Some("tab") => Some(Separator::Tab),
                    Some("semicolon") => Some(Separator::Semicolon),
                    Some("whitespace") => Some(Separator::Whitespace),
                    _ if value.is_null() => None,
                    _ => return Err("invalid separator"),
                }
            }
            "decimal" => {
                options.decimal = match value.as_str() {
                    Some("point") => Some(Decimal::Point),
                    Some("comma") => Some(Decimal::Comma),
                    _ if value.is_null() => None,
                    _ => return Err("invalid decimal separator"),
                }
            }
            "skip" => {
                options.skip = serde_json::from_value::<Option<u32>>(value)
                    .map_err(|_| "invalid skip count")?
                    .map(|count| count as usize)
            }
            "header" => {
                options.header =
                    serde_json::from_value(value).map_err(|_| "invalid header count")?
            }
            "comment" => {
                options.comment =
                    serde_json::from_value(value).map_err(|_| "invalid comment prefix")?
            }
            "missing" => {
                options.missing =
                    serde_json::from_value(value).map_err(|_| "invalid missing markers")?
            }
            "names" => {
                options.names = serde_json::from_value(value).map_err(|_| "invalid column names")?
            }
            _ => return Err("unknown import option"),
        }
    }
    Ok(options)
}

// Each numeric array includes a copy of the settings in its note.
pub(super) fn note_size(options: &Overrides) -> usize {
    let prefix = options.comment.as_ref().map_or(0, String::len);
    options
        .missing
        .iter()
        .flatten()
        .fold(prefix, |sum, marker| {
            sum.saturating_add(marker.len()).saturating_add(4)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_invalid_options() {
        for invalid in [
            "{",
            "[]",
            r#"{"other":null}"#,
            r#"{"encoding":"sjis"}"#,
            r#"{"sep":1}"#,
            r#"{"decimal":false}"#,
            r#"{"header":1.5}"#,
            r#"{"skip":-1}"#,
            r#"{"skip":4294967296}"#,
            r#"{"comment":[]}"#,
            r#"{"names":["x",1]}"#,
            r#"{"missing":"none"}"#,
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn null_settings_use_detection() {
        let options = parse(r#"{"sep":null, "skip":null, "missing":null}"#).unwrap();
        assert!(options.sep.is_none() && options.skip.is_none() && options.missing.is_none());
    }
}
