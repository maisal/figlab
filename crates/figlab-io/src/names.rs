//! Check explicit names and infer local names from source labels.

use figlab_core::names::{NameError, validate_name};
use std::collections::BTreeMap;

/// Derive local names in source order. Keep the original labels for display
/// and notes. A missing header supplies one `None` per column.
pub fn column_names(labels: &[Option<&str>]) -> Result<Vec<String>, NameError> {
    inferred_names(labels.iter().copied(), "col")
}

/// Derive folder or matrix names from file stems in import order. The caller
/// supplies basenames, without the final extension or directory components.
pub fn file_names(stems: &[&str]) -> Result<Vec<String>, NameError> {
    inferred_names(stems.iter().copied().map(Some), "file")
}

pub(crate) fn check_names(names: &[String]) -> Result<(), NameError> {
    let mut reserved = BTreeMap::new();
    for name in names {
        validate_name(name)?;
        reserve(&mut reserved, name)?;
    }
    Ok(())
}

fn reserve<'a>(reserved: &mut BTreeMap<String, &'a str>, raw: &'a str) -> Result<(), NameError> {
    let key = raw.to_ascii_lowercase();
    if let Some(other) = reserved.insert(key, raw) {
        return Err(if raw == other {
            NameError::Duplicate(raw.into())
        } else {
            NameError::CaseConflict {
                name: raw.into(),
                other: other.into(),
            }
        });
    }
    Ok(())
}

fn inferred_names<'a>(
    labels: impl Iterator<Item = Option<&'a str>>,
    prefix: &str,
) -> Result<Vec<String>, NameError> {
    // Reserve valid names first. A generated name must never force a later
    // column to give up its own name. Empty fields have no label to reserve.
    let mut reserved = BTreeMap::new();
    let mut names = Vec::new();
    for label in labels {
        let raw = label.unwrap_or_default();
        if !raw.is_empty() {
            reserve(&mut reserved, raw)?;
        }
        names.push(if validate_name(raw).is_ok() {
            raw.to_owned()
        } else {
            String::new()
        });
    }
    for (i, name) in names.iter_mut().enumerate() {
        if name.is_empty() {
            let base = format!("{prefix}{}", i + 1);
            *name = base.clone();
            let mut suffix = 2;
            while reserved.contains_key(name) {
                *name = format!("{base}_{suffix}");
                suffix += 1;
            }
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_valid_labels_and_uses_the_one_based_source_position() {
        let labels = [
            Some("Energy"),
            Some("2theta"),
            Some("fit"),
            Some("root"),
            Some("area"),
            Some("Energy (meV)"),
            Some("Δ"),
            Some(""),
            Some("a_b1"),
        ];
        assert_eq!(
            column_names(&labels).unwrap(),
            [
                "Energy", "col2", "col3", "col4", "area", "col6", "col7", "col8", "a_b1"
            ]
        );
        assert_eq!(column_names(&[None; 3]).unwrap(), ["col1", "col2", "col3"]);
        assert_eq!(labels[1], Some("2theta"));
    }

    #[test]
    fn checks_length_before_using_a_label() {
        let limit = "a".repeat(255);
        let over = "b".repeat(256);
        assert_eq!(
            column_names(&[Some(&limit), Some(&over)]).unwrap(),
            [limit.as_str(), "col2"]
        );
    }

    #[test]
    fn generated_names_avoid_earlier_and_later_names_in_any_case() {
        assert_eq!(
            column_names(&[
                Some(""),
                Some("Col1"),
                Some("COL1_2"),
                Some("col5"),
                Some("")
            ])
            .unwrap(),
            ["col1_3", "Col1", "COL1_2", "col5", "col5_2"]
        );
        assert_eq!(
            file_names(&["scan-1", "File1", "scan02", "load"]).unwrap(),
            ["file1_2", "File1", "scan02", "file4"]
        );
    }

    #[test]
    fn does_not_repair_duplicates_or_case_conflicts() {
        for label in ["x", "2theta", "fit"] {
            assert_eq!(
                column_names(&[Some(label), Some(label)]),
                Err(NameError::Duplicate(label.into()))
            );
        }
        assert_eq!(
            column_names(&[Some("time"), Some("Time")]),
            Err(NameError::CaseConflict {
                name: "Time".into(),
                other: "time".into()
            })
        );
        assert_eq!(file_names(&["scan", "SCAN"]).unwrap_err().code(), "E3003");
    }
}
