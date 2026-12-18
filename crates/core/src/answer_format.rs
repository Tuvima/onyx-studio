//! Answer format (P36, Settings > Advanced): plain text (default), any JSON, or JSON that matches a schema the
//! person pasted. It is sent to the model as `response_format` (Basalt, OpenAI and compatible servers), as the
//! JSON mime type and schema (Gemini), or refused in plain words (Claude).
//!
//! The schema is checked as a JSON Schema before it is saved, so a broken one never reaches a model.

use crate::chat_stream::ResponseFormat;
use crate::error::{OnyxError, Result};
use crate::store::{load_json, save_json};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What kind of answer to ask for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FormatMode {
    #[default]
    Text,
    Json,
    Schema,
}

/// The saved setting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AnswerFormat {
    pub mode: FormatMode,
    /// The JSON Schema text (kept even while another mode is chosen, so it is not lost).
    pub schema: String,
}

fn file(app: &Path) -> PathBuf {
    app.join("config").join("answer-format.json")
}

/// Checks that `text` is a JSON object that is a valid JSON Schema. Returns it parsed.
pub fn validate_schema(text: &str) -> std::result::Result<Value, String> {
    if text.trim().is_empty() {
        return Err("Paste a JSON Schema first.".into());
    }
    let v: Value = serde_json::from_str(text).map_err(|e| {
        format!(
            "That isn't valid JSON (line {}, column {}). Check the brackets, quotes and commas.",
            e.line(),
            e.column()
        )
    })?;
    if !v.is_object() {
        return Err("A schema has to be a JSON object, like {\"type\": \"object\", ...}.".into());
    }
    jsonschema::meta::validate(&v)
        .map_err(|e| format!("That JSON isn't a valid JSON Schema: {e}"))?;
    Ok(v)
}

/// The saved setting (plain text when nothing was saved).
pub fn load(app: &Path) -> Result<AnswerFormat> {
    load_json(&file(app))
}

/// Saves the setting. A schema must be valid when it is the chosen mode.
pub fn save(app: &Path, f: AnswerFormat) -> Result<AnswerFormat> {
    if f.mode == FormatMode::Schema {
        validate_schema(&f.schema).map_err(OnyxError::Invalid)?;
    } else if !f.schema.trim().is_empty() && f.schema.len() > 200_000 {
        return Err(OnyxError::Invalid("That schema is too long.".into()));
    }
    save_json(&file(app), &f)?;
    Ok(f)
}

impl AnswerFormat {
    /// What to send with a request (`None` for plain text). A saved schema that no longer validates falls back
    /// to plain text rather than failing every chat.
    pub fn to_request(&self) -> Option<ResponseFormat> {
        match self.mode {
            FormatMode::Text => None,
            FormatMode::Json => Some(ResponseFormat::Json),
            FormatMode::Schema => validate_schema(&self.schema)
                .ok()
                .map(ResponseFormat::Schema),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valid_schema_passes_and_broken_ones_say_why_in_plain_words() {
        assert!(validate_schema(
            r#"{"type":"object","properties":{"a":{"type":"string"}},"required":["a"]}"#
        )
        .is_ok());
        assert!(validate_schema("").unwrap_err().contains("Paste"));
        assert!(validate_schema("{not json")
            .unwrap_err()
            .contains("isn't valid JSON"));
        assert!(validate_schema("[1]").unwrap_err().contains("JSON object"));
        // Valid JSON, wrong as a schema: "type" must be a known type name.
        assert!(validate_schema(r#"{"type":"banana"}"#)
            .unwrap_err()
            .contains("valid JSON Schema"));
        assert!(validate_schema(r#"{"properties": 5}"#).is_err());
    }

    #[test]
    fn saving_keeps_text_by_default_and_refuses_a_bad_schema_only_when_it_is_in_use() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()).unwrap().to_request(), None);
        // A draft schema may be kept while another mode is chosen.
        save(
            dir.path(),
            AnswerFormat {
                mode: FormatMode::Json,
                schema: "{oops".into(),
            },
        )
        .unwrap();
        assert_eq!(
            load(dir.path()).unwrap().to_request(),
            Some(ResponseFormat::Json)
        );
        assert!(save(
            dir.path(),
            AnswerFormat {
                mode: FormatMode::Schema,
                schema: "{oops".into()
            }
        )
        .is_err());
        let ok = AnswerFormat {
            mode: FormatMode::Schema,
            schema: r#"{"type":"object"}"#.into(),
        };
        save(dir.path(), ok).unwrap();
        assert_eq!(
            load(dir.path()).unwrap().to_request(),
            Some(ResponseFormat::Schema(serde_json::json!({"type":"object"})))
        );
    }
}
