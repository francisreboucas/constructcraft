//! The three tools the model gets. The engine's catalog has hundreds of commands; sending every
//! schema with each request makes each answer slow and costly, so the model browses the catalog
//! (`list_commands`, `describe_command`) and runs a command (`run_command`) by name: all of the
//! catalog stays reachable, and each request stays small.

use crate::provider::ToolSpec;
use cc_engine::{CommandKind, Session};
use serde_json::{Value, json};

/// Longest tool result given back to the model, in characters.
const MAX_RESULT: usize = 12_000;
/// Longest description in a listing, in characters.
const MAX_BLURB: usize = 110;
/// Most commands one listing returns.
const MAX_LISTED: usize = 60;

/// The only `File` command the model may run: saving the open project. Opening, importing and exporting
/// stay with the person, who picks the files.
const ALLOWED_FILE_COMMANDS: [&str; 1] = ["project_save"];

/// What the model is told about the engine and how to work.
pub const SYSTEM: &str = "You are the assistant built into ConstructCraft, a BIM design program, and you act on the open \
project by running engine commands. Work fast and directly: do what was asked with as few calls as possible, and do not \
ask for confirmation of ordinary edits (each is one undo step). Find commands with list_commands (no query lists the \
areas; a query or group lists commands), read a command's parameters with describe_command, and run it with run_command. \
Lengths are meters, angles degrees, points [x, y]. Levels, types, views and materials accept an id or a name; elements \
take ids (see elements_list). Read the model (queries) before editing what you have not seen. If a command fails, read \
the error, correct the arguments and try again once. Answer briefly, in the language the user writes in.";

/// The tools offered with every request.
pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "list_commands".into(),
            description: "Browse the command catalog. With no arguments: the areas (groups) and how many commands each has. \
                          With `group` (an area name) or `query` (a word of the name or description): the matching commands."
                .into(),
            schema: json!({ "type": "object", "properties": {
                "group": { "type": "string", "description": "An area name from the first listing." },
                "query": { "type": "string", "description": "A word to look for in command names and descriptions." } } }),
        },
        ToolSpec {
            name: "describe_command".into(),
            description: "The full description and the JSON Schema of one command's parameters.".into(),
            schema: json!({ "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] }),
        },
        ToolSpec {
            name: "run_command".into(),
            description: "Run an engine command by name with its parameters; edits change the open project (one undo step each).".into(),
            schema: json!({ "type": "object", "properties": {
                "name": { "type": "string", "description": "The command's name." },
                "args": { "type": "object", "description": "The command's parameters (see describe_command)." } },
                "required": ["name"] }),
        }
    ]
}

fn short(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

fn kind_word(kind: CommandKind) -> &'static str {
    match kind {
        CommandKind::Query => "query",
        CommandKind::Edit => "edit",
        CommandKind::File => "file",
    }
}

/// The result as text for the model, bounded.
fn bounded(value: &Value) -> String {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "null".into());
    if text.chars().count() <= MAX_RESULT {
        return text;
    }
    let cut: String = text.chars().take(MAX_RESULT).collect();
    format!("{cut} …[cut: the result is longer; ask for less, e.g. filter or limit the query]")
}

/// Run one tool: its result text, or the reason it failed.
pub fn execute(session: &mut Session, name: &str, args: &Value) -> Result<String, String> {
    match name {
        "list_commands" => {
            let group = args.get("group").and_then(Value::as_str).map(str::to_lowercase);
            let query = args.get("query").and_then(Value::as_str).map(str::to_lowercase);
            let catalog = session.commands();
            if group.is_none() && query.is_none() {
                let mut groups: Vec<(String, usize)> = Vec::new();
                for c in &catalog {
                    match groups.iter_mut().find(|(g, _)| *g == c.group) {
                        Some((_, n)) => *n += 1,
                        None => groups.push((c.group.clone(), 1)),
                    }
                }
                let groups: Vec<Value> =
                    groups.into_iter().map(|(g, n)| json!({ "group": g, "commands": n })).collect();
                return Ok(bounded(&json!({ "groups": groups })));
            }
            let mut found: Vec<Value> = catalog
                .iter()
                .filter(|c| group.as_ref().is_none_or(|g| c.group.to_lowercase() == *g))
                .filter(|c| {
                    query.as_ref().is_none_or(|q| {
                        c.name.to_lowercase().contains(q.as_str()) || c.description.to_lowercase().contains(q.as_str())
                    })
                })
                .map(
                    |c| json!({ "name": c.name, "kind": kind_word(c.kind), "about": short(&c.description, MAX_BLURB) }),
                )
                .collect();
            let total = found.len();
            found.truncate(MAX_LISTED);
            Ok(bounded(&json!({ "total": total, "shown": found.len(), "commands": found })))
        }
        "describe_command" => {
            let target = args.get("name").and_then(Value::as_str).ok_or("describe_command needs a name")?;
            let info = session.commands().into_iter().find(|c| c.name == target);
            let info = info.ok_or_else(|| format!("unknown command: {target}; use list_commands"))?;
            Ok(bounded(&json!({ "name": info.name, "kind": kind_word(info.kind), "description": info.description,
                "parameters": info.input_schema })))
        }
        "run_command" => {
            let target = args.get("name").and_then(Value::as_str).ok_or("run_command needs a name")?;
            let params = args.get("args").cloned().unwrap_or_else(|| json!({}));
            let kind =
                session.kind_of(target).ok_or_else(|| format!("unknown command: {target}; use list_commands"))?;
            let files = session.commands().iter().any(|c| c.name == target && c.reads_files);
            if (kind == CommandKind::File || files) && !ALLOWED_FILE_COMMANDS.contains(&target) {
                return Err(format!(
                    "{target} works with files, which the person chooses: ask them to do it from the menus"
                ));
            }
            let result = session.execute(target, params);
            // What plugins printed is not for the model.
            let _ = session.take_extension_messages();
            match result {
                Ok(value) => Ok(bounded(&value)),
                Err(e) => {
                    Err(serde_json::to_string(&json!({ "error": e })).unwrap_or_else(|_| "command failed".into()))
                }
            }
        }
        other => Err(format!("unknown tool: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_is_browsed_described_and_run_by_name() {
        let mut s = Session::default();
        let groups = execute(&mut s, "list_commands", &json!({})).unwrap();
        assert!(groups.contains("\"groups\""), "{groups}");
        let found = execute(&mut s, "list_commands", &json!({ "query": "elements_list" })).unwrap();
        assert!(found.contains("elements_list"), "{found}");
        let described = execute(&mut s, "describe_command", &json!({ "name": "elements_list" })).unwrap();
        assert!(described.contains("parameters"), "{described}");
        assert!(execute(&mut s, "describe_command", &json!({ "name": "nope" })).is_err());
        let ran = execute(&mut s, "run_command", &json!({ "name": "elements_list", "args": {} }));
        assert!(ran.is_ok(), "{ran:?}");
        assert!(execute(&mut s, "run_command", &json!({ "name": "nope" })).is_err());
    }

    #[test]
    fn commands_that_pick_files_are_left_to_the_person() {
        let mut s = Session::default();
        let denied = execute(&mut s, "run_command", &json!({ "name": "project_open", "args": { "path": "x.ccad" } }));
        assert!(denied.unwrap_err().contains("files"));
    }

    #[test]
    fn long_results_are_cut() {
        let big = json!({ "text": "x".repeat(MAX_RESULT * 2) });
        let text = bounded(&big);
        assert!(text.chars().count() < MAX_RESULT + 200);
        assert!(text.contains("cut"));
    }
}
