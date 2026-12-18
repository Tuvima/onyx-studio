//! Saved instructions: a named system prompt (with an optional model and thinking level) that you can pick for
//! a chat. Stored in `<data>/config/instructions.json` next to the chats they apply to. They can be shared as a
//! `.onyx-instructions.json` file; importing one only reads text and never runs anything.

use crate::chats::{new_id, ModelRef};
use crate::error::{OnyxError, Result};
use crate::store::{load_json, save_json};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FILE_FORMAT: &str = "onyx-instructions";
pub const FILE_SUFFIX: &str = ".onyx-instructions.json";
const MAX_NAME: usize = 80;
const MAX_TEXT: usize = 20_000;
const MAX_FILE_BYTES: usize = 1_000_000;
const MAX_IN_FILE: usize = 200;
const THINKING: [&str; 3] = ["off", "quick", "deep"];

/// A saved instruction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Instruction {
    pub id: String,
    pub name: String,
    pub text: String,
    /// Model to switch to when this instruction is picked (optional).
    #[serde(default)]
    pub default_model: Option<ModelRef>,
    /// `off`, `quick` or `deep` (optional).
    #[serde(default)]
    pub thinking: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct InstructionsFile {
    instructions: Vec<Instruction>,
}

/// The shareable file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedFile {
    format: String,
    version: u32,
    instructions: Vec<SharedInstruction>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedInstruction {
    name: String,
    text: String,
    #[serde(default)]
    default_model: Option<ModelRef>,
    #[serde(default)]
    thinking: Option<String>,
}

/// A file ready to be saved or shared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstructionExport {
    pub file_name: String,
    pub mime: String,
    pub content: String,
}

fn file(app: &Path) -> PathBuf {
    app.join("config").join("instructions.json")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn bad(msg: &str) -> OnyxError {
    OnyxError::Invalid(msg.into())
}

fn clean(
    name: &str,
    text: &str,
    model: Option<ModelRef>,
    thinking: Option<String>,
) -> Result<(String, String, Option<ModelRef>, Option<String>)> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(bad("Give the instruction a name."));
    }
    if name.chars().count() > MAX_NAME {
        return Err(bad("That name is too long. Keep it under 80 letters."));
    }
    if text.chars().count() > MAX_TEXT {
        return Err(bad(
            "That instruction is too long. Keep it under 20,000 letters.",
        ));
    }
    if let Some(t) = &thinking {
        if !THINKING.contains(&t.as_str()) {
            return Err(bad("The thinking level must be off, quick or deep."));
        }
    }
    let model = model.filter(|m| !m.model.is_empty() || m.provider != "local");
    if let Some(m) = &model {
        let ok = |s: &str| s.len() <= 200 && !s.chars().any(|c| c.is_control());
        if !ok(&m.provider) || !ok(&m.model) || m.provider.is_empty() {
            return Err(bad("The model in this instruction isn't valid."));
        }
    }
    Ok((name, text.to_string(), model, thinking))
}

/// All saved instructions, oldest first.
pub fn list(app: &Path) -> Result<Vec<Instruction>> {
    Ok(load_json::<InstructionsFile>(&file(app))?.instructions)
}

/// One instruction by id (none when it doesn't exist or can't be read).
pub fn get(app: &Path, id: &str) -> Option<Instruction> {
    list(app).ok()?.into_iter().find(|i| i.id == id)
}

/// Saves an instruction. An empty id makes a new one; an id that does not exist yet is kept as given (this is
/// how "undo" brings a deleted instruction back).
pub fn save(app: &Path, mut item: Instruction) -> Result<Instruction> {
    let (name, text, model, thinking) = clean(
        &item.name,
        &item.text,
        item.default_model.take(),
        item.thinking.take(),
    )?;
    item.name = name;
    item.text = text;
    item.default_model = model;
    item.thinking = thinking;
    if item.id.is_empty() {
        item.id = new_id();
    } else if !valid_id(&item.id) {
        return Err(bad("That instruction doesn't exist."));
    }
    if item.created_at.is_empty() {
        item.created_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    }
    let mut f: InstructionsFile = load_json(&file(app))?;
    match f.instructions.iter_mut().find(|i| i.id == item.id) {
        Some(slot) => *slot = item.clone(),
        None => f.instructions.push(item.clone()),
    }
    save_json(&file(app), &f)?;
    Ok(item)
}

/// Deletes an instruction. Chats that used it simply have none any more.
pub fn delete(app: &Path, id: &str) -> Result<()> {
    let mut f: InstructionsFile = load_json(&file(app))?;
    f.instructions.retain(|i| i.id != id);
    save_json(&file(app), &f)
}

/// Makes a copy named "<name> copy".
pub fn duplicate(app: &Path, id: &str) -> Result<Instruction> {
    let original = get(app, id)
        .ok_or_else(|| OnyxError::NotFound("That instruction doesn't exist.".into()))?;
    let name: String = format!("{} copy", original.name)
        .chars()
        .take(MAX_NAME)
        .collect();
    save(
        app,
        Instruction {
            id: String::new(),
            name,
            created_at: String::new(),
            ..original
        },
    )
}

fn file_name_for(name: &str) -> String {
    let base = crate::chats::safe_name(name);
    let base = base.trim_end_matches('.');
    format!(
        "{}{}",
        if base.is_empty() {
            "instructions"
        } else {
            base
        },
        FILE_SUFFIX
    )
}

fn to_shared(i: &Instruction) -> SharedInstruction {
    SharedInstruction {
        name: i.name.clone(),
        text: i.text.clone(),
        default_model: i.default_model.clone(),
        thinking: i.thinking.clone(),
    }
}

/// One instruction as a shareable `.onyx-instructions.json` file.
pub fn export(app: &Path, id: &str) -> Result<InstructionExport> {
    let i = get(app, id)
        .ok_or_else(|| OnyxError::NotFound("That instruction doesn't exist.".into()))?;
    let shared = SharedFile {
        format: FILE_FORMAT.into(),
        version: 1,
        instructions: vec![to_shared(&i)],
    };
    Ok(InstructionExport {
        file_name: file_name_for(&i.name),
        mime: "application/json".into(),
        content: serde_json::to_string_pretty(&shared)?,
    })
}

/// Reads a shared file and saves its instructions as new ones (new ids; nothing is replaced). The file is only
/// checked and read as text: it can hold a name, the instruction text, a model name and a thinking level, and
/// nothing in it is ever run. Anything unexpected makes the whole import fail with a plain message.
pub fn import(app: &Path, content: &str) -> Result<Vec<Instruction>> {
    if content.len() > MAX_FILE_BYTES {
        return Err(bad("That file is too big to be an instructions file."));
    }
    let not_ours = || bad("That isn't an Onyx Studio instructions file.");
    let parsed: SharedFile = serde_json::from_str(content).map_err(|_| not_ours())?;
    if parsed.format != FILE_FORMAT || parsed.version != 1 {
        return Err(not_ours());
    }
    if parsed.instructions.is_empty() || parsed.instructions.len() > MAX_IN_FILE {
        return Err(bad("That file has no instructions, or too many."));
    }
    let mut checked = Vec::new();
    for s in parsed.instructions {
        let (name, text, model, thinking) = clean(&s.name, &s.text, s.default_model, s.thinking)?;
        checked.push((name, text, model, thinking));
    }
    let mut saved = Vec::new();
    for (name, text, default_model, thinking) in checked {
        saved.push(save(
            app,
            Instruction {
                id: String::new(),
                name,
                text,
                default_model,
                thinking,
                created_at: String::new(),
            },
        )?);
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, text: &str) -> Instruction {
        Instruction {
            id: String::new(),
            name: name.into(),
            text: text.into(),
            default_model: None,
            thinking: None,
            created_at: String::new(),
        }
    }

    #[test]
    fn create_edit_duplicate_delete_and_undo() {
        let dir = tempfile::tempdir().unwrap();
        let a = save(dir.path(), item("Coding helper", "You write clear code.")).unwrap();
        assert!(!a.id.is_empty());
        let mut edited = a.clone();
        edited.text = "You write tested code.".into();
        edited.thinking = Some("deep".into());
        save(dir.path(), edited).unwrap();
        assert_eq!(list(dir.path()).unwrap().len(), 1);
        assert_eq!(
            get(dir.path(), &a.id).unwrap().thinking.as_deref(),
            Some("deep")
        );
        let copy = duplicate(dir.path(), &a.id).unwrap();
        assert_eq!(copy.name, "Coding helper copy");
        assert_ne!(copy.id, a.id);
        delete(dir.path(), &a.id).unwrap();
        assert!(get(dir.path(), &a.id).is_none());
        // Undo: saving the same instruction again keeps its id.
        let back = save(dir.path(), a.clone()).unwrap();
        assert_eq!(back.id, a.id);
        assert_eq!(list(dir.path()).unwrap().len(), 2);
    }

    #[test]
    fn refuses_bad_input_with_plain_messages() {
        let dir = tempfile::tempdir().unwrap();
        assert!(save(dir.path(), item("  ", "x")).is_err());
        assert!(save(dir.path(), item(&"n".repeat(81), "x")).is_err());
        assert!(save(dir.path(), item("ok", &"t".repeat(20_001))).is_err());
        let mut i = item("ok", "x");
        i.thinking = Some("extreme".into());
        assert!(save(dir.path(), i).is_err());
        let mut i = item("ok", "x");
        i.id = "../evil".into();
        assert!(save(dir.path(), i).is_err());
    }

    #[test]
    fn export_then_import_round_trips_into_new_instructions() {
        let dir = tempfile::tempdir().unwrap();
        let mut i = item("Friendly tutor", "Explain simply.");
        i.default_model = Some(ModelRef {
            provider: "openai".into(),
            model: "gpt".into(),
        });
        i.thinking = Some("quick".into());
        let a = save(dir.path(), i).unwrap();
        let file = export(dir.path(), &a.id).unwrap();
        assert_eq!(file.file_name, "Friendly tutor.onyx-instructions.json");
        assert!(!file.content.contains(&a.id), "ids are not shared");
        let other = tempfile::tempdir().unwrap();
        let got = import(other.path(), &file.content).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "Friendly tutor");
        assert_eq!(got[0].text, "Explain simply.");
        assert_eq!(got[0].thinking.as_deref(), Some("quick"));
        assert_eq!(got[0].default_model.as_ref().unwrap().provider, "openai");
        assert_ne!(got[0].id, a.id);
        // Importing twice adds copies; nothing is replaced.
        import(other.path(), &file.content).unwrap();
        assert_eq!(list(other.path()).unwrap().len(), 2);
    }

    #[test]
    fn import_validates_and_changes_nothing_when_a_file_is_wrong() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            "not json",
            "{}",
            r#"{"format":"something-else","version":1,"instructions":[]}"#,
            r#"{"format":"onyx-instructions","version":2,"instructions":[{"name":"a","text":"b"}]}"#,
            r#"{"format":"onyx-instructions","version":1,"instructions":[]}"#,
            r#"{"format":"onyx-instructions","version":1,"instructions":[{"name":"ok","text":"fine"},{"name":"","text":"x"}]}"#,
            r#"{"format":"onyx-instructions","version":1,"instructions":[{"name":"a","text":"b","thinking":"max"}]}"#,
            r#"{"format":"onyx-instructions","version":1,"instructions":[{"name":"a","text":"b","command":"rm -rf /"}], "script": 1, "instructions2": 3, "x":}"#,
        ] {
            assert!(import(dir.path(), bad).is_err(), "{bad}");
        }
        assert!(
            list(dir.path()).unwrap().is_empty(),
            "a bad file saves nothing"
        );
        assert!(import(dir.path(), &"x".repeat(MAX_FILE_BYTES + 1)).is_err());
    }

    #[test]
    fn extra_fields_in_a_file_are_ignored_not_run() {
        let dir = tempfile::tempdir().unwrap();
        let got = import(
            dir.path(),
            r#"{"format":"onyx-instructions","version":1,"instructions":[{"name":"a","text":"b","command":"rm -rf /","id":"../../x"}]}"#,
        )
        .unwrap();
        assert_eq!(got[0].name, "a");
        assert!(valid_id(&got[0].id));
    }
}
