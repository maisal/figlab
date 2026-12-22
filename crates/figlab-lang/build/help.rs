//! Render the public table once. Help needs no JSON parser at runtime.

use serde_json::Value;
use std::fmt::Write;

pub fn generate(table: &Value) -> String {
    let mut out = String::from("&[\n");
    for entry in items(&table["entries"]) {
        let name = word(&entry["name"]);
        let kind = word(&entry["kind"]);
        let text = render(entry, &table["colors"]);
        let json = entry.to_string();
        writeln!(
            out,
            "Entry {{name: {name:?}, kind: {kind:?}, text: {text:?}, json: {json:?}}},"
        )
        .unwrap();
    }
    out.push(']');
    out
}

fn word(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn words(value: &Value) -> String {
    items(value).iter().map(word).collect::<Vec<_>>().join(", ")
}

fn field(out: &mut String, item: &Value, option: bool) {
    let mut labels = Vec::new();
    let types = match &item["type"] {
        Value::Array(types) => types.as_slice(),
        single => std::slice::from_ref(single),
    };
    for ty in types.iter().map(word) {
        if matches!(ty, "record" | "list") {
            labels.push(format!("{ty} of {}", word(&item["of"])));
        } else {
            labels.push(ty.to_owned());
        }
    }
    let mut details = vec![labels.join(" or ")];
    let required = if option {
        item["required"] == true
    } else {
        item["optional"] != true
    };
    details.push(if required { "required" } else { "optional" }.into());
    if item["index"] == true {
        details.push("index allowed".into());
    }
    if item["parent"] == true {
        details.push("or ..".into());
    }
    if let Some(dims) = item["dims"].as_array() {
        details.push(
            dims.iter()
                .map(|d| format!("{d}D"))
                .collect::<Vec<_>>()
                .join(" or "),
        );
    }
    for key in ["default", "min", "max"] {
        if let Some(value) = item.get(key) {
            let text = match value {
                Value::String(s) if item["type"] == "string" => {
                    format!("\"{}\"", s.replace('"', "\"\""))
                }
                Value::String(s) => s.clone(),
                _ => value.to_string(),
            };
            details.push(format!("{key} {text}"));
        }
    }
    let prefix = if item["prefix"] == "vs" { "vs " } else { "" };
    let suffix = if option || item["named"] == true {
        "="
    } else {
        ""
    };
    writeln!(
        out,
        "  {prefix}{}{suffix} ({})  {}",
        word(&item["name"]),
        details.join(", "),
        word(&item["doc"])
    )
    .unwrap();
    if item["values"].is_array() {
        writeln!(out, "    {}", words(&item["values"])).unwrap();
    }
}

fn render(entry: &Value, colors: &Value) -> String {
    let mut out = format!(
        "{} ({})\n{}\n",
        word(&entry["name"]),
        word(&entry["kind"]),
        word(&entry["doc"])
    );
    for (key, title) in [("args", "Arguments"), ("options", "Options")] {
        if !items(&entry[key]).is_empty() {
            writeln!(out, "\n{title}").unwrap();
            for item in items(&entry[key]) {
                field(&mut out, item, key == "options");
                if item["type"] == "color" {
                    writeln!(out, "    #rrggbb, #rrggbbaa or a named color").unwrap();
                    for (name, hex) in colors.as_object().unwrap() {
                        writeln!(out, "    {name} {}", word(hex)).unwrap();
                    }
                }
            }
        }
    }
    if let Some(ret) = entry.get("returns") {
        writeln!(
            out,
            "\nReturns ({})  {}",
            word(&ret["type"]),
            word(&ret["doc"])
        )
        .unwrap();
    }
    for result in items(&entry["creates"]) {
        write!(out, "\nCreates {}", word(&result["kind"])).unwrap();
        if result["name_from"].is_array() {
            write!(out, " (name from {})", words(&result["name_from"])).unwrap();
        }
        writeln!(out, "  {}", word(&result["doc"])).unwrap();
        for child in items(&result["contents"]) {
            writeln!(
                out,
                "  {} ({})  {}",
                word(&child["name"]),
                word(&child["kind"]),
                word(&child["doc"])
            )
            .unwrap();
        }
    }
    if let Some(body) = entry["body"].as_str() {
        writeln!(out, "\nFormula\n  y = {body}").unwrap();
        if let Some(display) = entry["display"].as_str() {
            writeln!(out, "  {display} (figlab text)").unwrap();
        }
        writeln!(
            out,
            "\nParameters (units use {} and y)",
            words(&entry["inputs"])
        )
        .unwrap();
        for param in items(&entry["params"]) {
            quantity(&mut out, param);
        }
        if let Some(guess) = entry["guess"].as_str() {
            writeln!(out, "\nInitial estimates\n  {guess}").unwrap();
        }
        if !items(&entry["derived"]).is_empty() {
            writeln!(out, "\nDerived quantities").unwrap();
            for derived in items(&entry["derived"]) {
                quantity(&mut out, derived);
            }
        }
    }
    if !items(&entry["examples"]).is_empty() {
        writeln!(out, "\nExamples").unwrap();
        for example in items(&entry["examples"]) {
            writeln!(out, "  {}", word(example)).unwrap();
        }
    }
    out
}

fn quantity(out: &mut String, item: &Value) {
    write!(out, "  {}", word(&item["name"])).unwrap();
    if let Some(expr) = item["expr"].as_str() {
        write!(out, " = {expr}").unwrap();
    }
    if let Some(unit) = item["unit"].as_str() {
        write!(out, " (unit {unit})").unwrap();
    }
    writeln!(out, "  {}", word(&item["doc"])).unwrap();
    if let Some(condition) = item["constraint"].as_str() {
        writeln!(out, "    {condition}").unwrap();
    }
}
