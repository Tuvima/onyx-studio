//! Chats and projects, stored provider-neutral so a conversation can switch between the local AI and any
//! cloud model. One JSON file per chat in `<data>/chats/<id>.json`, projects in `<data>/chats/projects.json`,
//! project files in `<data>/chats/files/<project id>/`, pictures and documents sent in a chat in
//! `<data>/chats/attachments/<chat id>/`.

use crate::chat_stream::{
    degrade_images, Batcher, ChatEvent, ChatOptions, Delta, Stats, ToolCall, WireMessage, WirePart,
    WireRole,
};
use crate::tools::{
    self, Approvals, BuiltinTools, Decision, ToolEvent, ToolOutput, ToolRunner, ToolSettings,
    ToolStatus,
};
use crate::error::{ApiError, OnyxError, Result};
use crate::mcp::{ExposedTool, McpManager};
use crate::providers::openai::Local;
use crate::providers::{guess_reads_images, Provider, ProviderService};
use crate::secrets::SecretStore;
use crate::store::{load_json, save_json};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// Account name of the key Basalt is started with when this PC is shared.
pub const BASALT_KEY_ACCOUNT: &str = "basalt-api-key";

pub use crate::chat_stream::Stats as MessageStats;

/// A model: where it runs and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRef {
    /// `local`, `openai`, `anthropic`, `gemini`, `openrouter` or `compat:<id>`.
    pub provider: String,
    pub model: String,
}

impl ModelRef {
    pub fn local(model: &str) -> Self {
        ModelRef {
            provider: "local".into(),
            model: model.into(),
        }
    }
}

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    User,
    Assistant,
    System,
    /// Results of tools the assistant used (P33).
    Tool,
}

/// A piece of a message. Files are paths relative to the chats folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Part {
    Text {
        text: String,
    },
    Image {
        file: String,
        mime: String,
    },
    Document {
        file: String,
        name: String,
        mime: String,
    },
    /// A tool the assistant asked to use (stored on its message).
    ToolCall {
        id: String,
        name: String,
        /// Plain words, for example "Read D:\\Notes\\budget.txt".
        summary: String,
        /// The arguments as JSON text.
        arguments: String,
        /// Gemini's thought signature for this call (sent back with it); missing in older chats.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought_signature: Option<String>,
    },
    /// What a tool returned, or why it did not run (stored on a `tool` message).
    ToolResult {
        call_id: String,
        name: String,
        /// `done`, `declined` or `failed`.
        status: String,
        content: String,
    },
}

/// One message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub parts: Vec<Part>,
    pub model: Option<ModelRef>,
    pub stats: Option<Stats>,
    pub reasoning: Option<String>,
    /// How long the model thought, in milliseconds (first reasoning words to first answer words).
    /// Missing in chats saved before this was recorded.
    #[serde(default)]
    pub reasoning_ms: Option<u64>,
    pub created_at: String,
    /// The message this one answers or follows. Missing in chats saved before branches existed (those are
    /// one straight line; the order of `Chat::messages` gives the parents).
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Ids of every version at this spot (this message and its alternatives), oldest first. Filled in when a
    /// chat is read, only when there is more than one; never stored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub siblings: Vec<String>,
    /// A line shown under the answer, for example that the exact answer format was off while tools were on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub project_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub model: ModelRef,
    /// The messages on the branch being shown, oldest first. A chat saved before branches existed is one branch.
    pub messages: Vec<Message>,
    /// Messages on other branches (edited-away questions, earlier answers and what followed). Kept on disk so
    /// no branch is ever lost; left out when a chat is read (see [`Message::siblings`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_messages: Vec<Message>,
    /// The saved instruction (system prompt) chosen for this chat, if any.
    #[serde(default)]
    pub instruction_id: Option<String>,
    /// Why the last reply didn't arrive, kept so the screen can show it under the message (also after the chat is
    /// reopened). Set only by the app when a reply fails; the screen never writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_error: Option<ReplyError>,
}

/// Why a reply failed, in plain words, with what to offer (saved in the chat).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyError {
    /// The message the reply was for (the error is shown under it, while it is still the last one).
    pub after_message_id: Option<String>,
    pub code: String,
    pub message: String,
    pub fix: Option<String>,
    /// `ram-low` when the engine stopped because the PC is almost out of free memory (offers "Use less memory"),
    /// otherwise `other`.
    pub kind: String,
    /// Free memory the engine reported, in MiB (for `ram-low`).
    pub free_mib: Option<u64>,
    /// The engine's own words, behind "Show details".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    /// For `low-memory`: the programs using the most memory when it happened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub programs: Option<Vec<crate::error::ProgramMemory>>,
}

pub use crate::error::ram_stop_free_mib;

/// Turns a failed reply into the saved, plain-English error.
pub fn reply_error_for(e: &OnyxError, after: Option<String>) -> ReplyError {
    reply_error_from(ApiError::from(e), after)
}

/// The saved error for a UI error (see [`reply_error_for`]).
pub fn reply_error_from(api: ApiError, after: Option<String>) -> ReplyError {
    let low = api.code == "low-memory";
    ReplyError {
        after_message_id: after,
        free_mib: if low { api.details.as_deref().and_then(ram_stop_free_mib) } else { None },
        kind: if low { "ram-low" } else { "other" }.into(),
        code: api.code,
        message: api.message,
        fix: api.fix,
        details: api.details,
        programs: api.programs,
    }
}

/// A chat in the list (without its messages).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub project_id: Option<String>,
    pub updated_at: String,
    pub model: ModelRef,
}

/// A file kept with a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFile {
    pub name: String,
    /// Relative to the chats folder.
    pub path: String,
    pub size: u64,
}

/// A project: instructions and files shared by its chats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub instructions: String,
    pub files: Vec<ProjectFile>,
    pub default_model: Option<ModelRef>,
    pub created_at: String,
}

/// A part the screen sends: pictures and documents carry their bytes as base64.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum IncomingPart {
    Text {
        text: String,
    },
    Image {
        name: String,
        mime: String,
        data: String,
    },
    Document {
        name: String,
        mime: String,
        data: String,
    },
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ProjectsFile {
    projects: Vec<Project>,
}

// ---------- helpers ----------

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// A new unique id (sorts roughly by time).
pub fn new_id() -> String {
    use rand::RngExt;
    format!(
        "{:x}-{:08x}",
        chrono::Utc::now().timestamp_millis(),
        rand::rng().random::<u32>()
    )
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && id != "projects"
}

fn check_id(id: &str) -> Result<()> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(OnyxError::Invalid(
            "That chat or project doesn't exist.".into(),
        ))
    }
}

/// A file name that cannot escape its folder.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    if cleaned.is_empty() {
        "file".into()
    } else {
        cleaned.chars().take(120).collect()
    }
}

/// Mime type from a file name's ending.
pub fn mime_for(name: &str) -> String {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "xml" => "application/xml",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// The first six words of a message, as a chat title.
pub fn title_from(text: &str) -> String {
    let t: Vec<&str> = text.split_whitespace().take(6).collect();
    let t = t.join(" ");
    if t.is_empty() {
        "New chat".into()
    } else {
        t.chars().take(80).collect()
    }
}

fn chats_dir(app: &Path) -> PathBuf {
    app.join("chats")
}

fn chat_file(app: &Path, id: &str) -> PathBuf {
    chats_dir(app).join(format!("{id}.json"))
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn unb64(data: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|_| OnyxError::Invalid("A file you attached could not be read.".into()))
}

// ---------- chats ----------

/// All chats, newest first.
pub fn list_chats(app: &Path) -> Result<Vec<ChatSummary>> {
    let mut out = Vec::new();
    let dir = chats_dir(app);
    if !dir.is_dir() {
        return Ok(out);
    }
    for entry in std::fs::read_dir(&dir)? {
        let path = entry?.path();
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if path.extension().and_then(|e| e.to_str()) != Some("json") || !valid_id(stem) {
            continue;
        }
        // One damaged file must not hide the rest.
        if let Ok(Some(c)) = load_json::<Option<Chat>>(&path) {
            out.push(ChatSummary {
                id: c.id,
                title: c.title,
                project_id: c.project_id,
                updated_at: c.updated_at,
                model: c.model,
            });
        }
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(out)
}

/// One chat with the messages on its shown branch. Where a message has other versions, its `siblings` lists them.
pub fn get_chat(app: &Path, id: &str) -> Result<Chat> {
    let mut chat = load_full(app, id)?;
    fill_siblings(&mut chat);
    chat.other_messages.clear();
    Ok(chat)
}

/// A chat with every branch, as stored. Chats saved before branches existed come back as one branch.
pub(crate) fn load_full(app: &Path, id: &str) -> Result<Chat> {
    check_id(id)?;
    let path = chat_file(app, id);
    if !path.exists() {
        return Err(OnyxError::NotFound(
            "That chat doesn't exist any more.".into(),
        ));
    }
    let mut chat = load_json::<Option<Chat>>(&path)?
        .ok_or_else(|| OnyxError::NotFound("That chat doesn't exist any more.".into()))?;
    link_path(&mut chat);
    Ok(chat)
}

/// One writer of chat files at a time (see [`save_chat`]).
static CHAT_WRITES: Mutex<()> = Mutex::new(());

fn write_lock() -> std::sync::MutexGuard<'static, ()> {
    CHAT_WRITES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Chat files deleted while this app runs. A reply still finishing (stopped, but not yet saved) must not bring a
/// deleted chat back by saving into it. Chat ids are random, so a deleted id is never used again.
fn deleted_chats() -> std::sync::MutexGuard<'static, std::collections::HashSet<std::path::PathBuf>> {
    static DELETED: std::sync::OnceLock<Mutex<std::collections::HashSet<std::path::PathBuf>>> = std::sync::OnceLock::new();
    DELETED.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes a chat exactly as given (every branch) and updates the search index. Hold [`write_lock`].
/// A chat deleted earlier in this run is not written again.
fn write_full(app: &Path, chat: &mut Chat) -> Result<()> {
    if deleted_chats().contains(&chat_file(app, &chat.id)) {
        return Ok(());
    }
    for m in chat
        .messages
        .iter_mut()
        .chain(chat.other_messages.iter_mut())
    {
        m.siblings.clear();
    }
    save_json(&chat_file(app, &chat.id), &*chat)?;
    crate::search::index_chat(app, chat);
    Ok(())
}

/// Saves a chat. An empty id makes a new chat. Returns the saved chat.
///
/// `messages` is the branch to show. Every message already stored that is not on it is kept as another
/// branch, so saving a chat (for example to change its model) can never lose a branch.
pub fn save_chat(app: &Path, chat: Chat) -> Result<Chat> {
    save_chat_with(app, chat, false)
}

/// Saves a chat whose shown branch is exactly `chat.messages` (used when sending, editing, answering again and
/// finishing an answer). Unlike [`save_chat`], a shorter shown branch is not mistaken for a stale screen copy.
fn save_chat_exact(app: &Path, chat: Chat) -> Result<Chat> {
    save_chat_with(app, chat, true)
}

/// `exact` keeps the shown branch as given. Otherwise (the screen saving its copy), a message list that is only
/// the start of the stored shown branch is a stale copy, for example saved when the person changed the model while
/// an answer was still being written: the stored branch stays shown and only the chat's own details update.
fn save_chat_with(app: &Path, mut chat: Chat, exact: bool) -> Result<Chat> {
    // Read-merge-write must not interleave with another writer (for example an answer finishing while the
    // screen or a paired device saves or picks a branch), or the other writer's messages would be lost.
    let _w = write_lock();
    let stamp = now();
    if chat.id.is_empty() {
        chat.id = new_id();
        if chat.created_at.is_empty() {
            chat.created_at = stamp.clone();
        }
    }
    check_id(&chat.id)?;
    if chat.created_at.is_empty() {
        chat.created_at = stamp.clone();
    }
    chat.updated_at = stamp;
    let stored: Option<Chat> = if chat_file(app, &chat.id).exists() {
        load_json::<Option<Chat>>(&chat_file(app, &chat.id))?.map(|mut c| {
            link_path(&mut c);
            c
        })
    } else {
        None
    };
    for m in chat
        .messages
        .iter_mut()
        .chain(chat.other_messages.iter_mut())
    {
        m.siblings.clear();
    }
    link_path(&mut chat);
    if let Some(stored) = stored.as_ref().filter(|_| !exact) {
        if chat.messages.len() < stored.messages.len()
            && chat
                .messages
                .iter()
                .zip(&stored.messages)
                .all(|(a, b)| a.id == b.id)
        {
            chat.messages = stored.messages.clone();
        }
    }
    sanitize_file_parts(&mut chat, stored.as_ref())?;
    // Keep every stored message that is not on the branch being saved.
    let mut kept: Vec<Message> = Vec::new();
    let on_path = |id: &str, chat: &Chat| chat.messages.iter().any(|m| m.id == id);
    let candidates = chat.other_messages.clone().into_iter().chain(
        stored
            .iter()
            .flat_map(|c| c.messages.iter().chain(c.other_messages.iter()).cloned()),
    );
    for m in candidates {
        if !on_path(&m.id, &chat) && !kept.iter().any(|k| k.id == m.id) {
            kept.push(m);
        }
    }
    chat.other_messages = kept;
    if !exact {
        // The screen never owns the reply error, so its older copy can't bring back or wipe one.
        chat.reply_error = stored.as_ref().and_then(|c| c.reply_error.clone());
    }
    if chat.instruction_id.as_deref().is_some_and(|i| i.is_empty()) {
        chat.instruction_id = None;
    }
    write_full(app, &mut chat)?;
    fill_siblings(&mut chat);
    chat.other_messages.clear();
    Ok(chat)
}

// ---------- branches ----------

/// Gives each message on the shown branch its parent when it has none (chats saved before branches).
fn link_path(chat: &mut Chat) {
    let mut prev: Option<String> = None;
    for m in &mut chat.messages {
        if m.parent_id.is_none() {
            m.parent_id = prev.clone();
        }
        prev = Some(m.id.clone());
    }
}

fn arena(chat: &Chat) -> impl Iterator<Item = &Message> {
    chat.messages.iter().chain(chat.other_messages.iter())
}

fn find_message<'a>(chat: &'a Chat, id: &str) -> Option<&'a Message> {
    arena(chat).find(|m| m.id == id)
}

/// The versions at one spot, oldest first.
fn children_of<'a>(chat: &'a Chat, parent: Option<&str>) -> Vec<&'a Message> {
    let mut v: Vec<&Message> = arena(chat)
        .filter(|m| m.parent_id.as_deref() == parent)
        .collect();
    v.sort_by(|a, b| (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id)));
    v
}

/// Ids from the first message down to `id`.
fn ids_to(chat: &Chat, id: &str) -> Option<Vec<String>> {
    let mut out = vec![find_message(chat, id)?.id.clone()];
    while let Some(parent) =
        find_message(chat, out.last().expect("not empty")).and_then(|m| m.parent_id.clone())
    {
        if out.contains(&parent) || find_message(chat, &parent).is_none() {
            break;
        }
        out.push(parent);
    }
    out.reverse();
    Some(out)
}

/// Makes the branch ending at `ids` the shown one; everything else stays as other branches.
fn set_path(chat: &mut Chat, ids: &[String]) {
    let all: Vec<Message> = chat
        .messages
        .drain(..)
        .chain(chat.other_messages.drain(..))
        .collect();
    let mut shown = Vec::new();
    for id in ids {
        if let Some(m) = all.iter().find(|m| &m.id == id) {
            shown.push(m.clone());
        }
    }
    chat.other_messages = all.into_iter().filter(|m| !ids.contains(&m.id)).collect();
    chat.messages = shown;
}

/// Shows the branch that contains `id`: from the first message to `id`, then on through the newest version
/// at each later spot.
fn show_message(chat: &mut Chat, id: &str) -> Result<()> {
    if chat.messages.iter().any(|m| m.id == id) {
        return Ok(());
    }
    let mut ids = ids_to(chat, id)
        .ok_or_else(|| OnyxError::NotFound("That message isn't in this chat any more.".into()))?;
    loop {
        let last = ids.last().expect("not empty").clone();
        let next = children_of(chat, Some(&last))
            .last()
            .map(|m| m.id.clone())
            .filter(|n| !ids.contains(n));
        match next {
            Some(n) => ids.push(n),
            None => break,
        }
    }
    set_path(chat, &ids);
    Ok(())
}

fn fill_siblings(chat: &mut Chat) {
    let groups: Vec<(Option<String>, Vec<String>)> = chat
        .messages
        .iter()
        .map(|m| {
            let ids: Vec<String> = children_of(chat, m.parent_id.as_deref())
                .iter()
                .map(|c| c.id.clone())
                .collect();
            (m.parent_id.clone(), ids)
        })
        .collect();
    for (m, (_, ids)) in chat.messages.iter_mut().zip(groups) {
        m.siblings = if ids.len() > 1 { ids } else { Vec::new() };
    }
}

/// Shows another branch: the one that contains the message `message_id` (an alternative of a shown message,
/// or any message found by search). Nothing is deleted. Returns the chat.
pub fn select_branch(app: &Path, chat_id: &str, message_id: &str) -> Result<Chat> {
    let _w = write_lock();
    let mut chat = load_full(app, chat_id)?;
    show_message(&mut chat, message_id)?;
    write_full(app, &mut chat)?;
    fill_siblings(&mut chat);
    chat.other_messages.clear();
    Ok(chat)
}

/// A file reference is only ever `attachments/<chat id>/<name>`: no absolute paths, no `..`, no odd separators.
fn valid_attachment_path(chat_id: &str, file: &str) -> bool {
    let prefix = format!("attachments/{chat_id}/");
    let Some(name) = file.strip_prefix(&prefix) else {
        return false;
    };
    !name.is_empty()
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains(':')
        && !file.contains("//")
}

/// A file kept with a chat, read for showing or saving (a picture a cloud model made, for example).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentData {
    pub name: String,
    pub mime: String,
    /// The file's bytes, base64.
    pub data: String,
}

/// Reads one attachment of a chat (`attachments/<chat id>/<name>` only, so no other file can be asked for).
pub fn read_attachment(app: &Path, chat_id: &str, file: &str) -> Result<AttachmentData> {
    use base64::Engine;
    check_id(chat_id)?;
    if !valid_attachment_path(chat_id, file) {
        return Err(OnyxError::Invalid("That isn't a file of this chat.".into()));
    }
    // Only pictures are read back for showing: a document of the chat stays where it is.
    if !mime_for(file).starts_with("image/") {
        return Err(OnyxError::Invalid("Only pictures can be shown.".into()));
    }
    let path = chats_dir(app).join(file);
    let meta = std::fs::metadata(&path)
        .map_err(|_| OnyxError::NotFound("That file isn't there any more.".into()))?;
    if meta.len() > 40 * 1024 * 1024 {
        return Err(OnyxError::Invalid("That file is too big to show.".into()));
    }
    let bytes = std::fs::read(&path)?;
    let name = file.rsplit('/').next().unwrap_or(file).to_string();
    Ok(AttachmentData {
        mime: mime_for(&name),
        name,
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

#[cfg(test)]
mod read_attachment_tests {
    use super::*;

    fn put(app: &Path, rel: &str, bytes: &[u8]) {
        let p = chats_dir(app).join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    /// 0.9.1: the chat shows sent pictures as thumbnails through `read_attachment`, so it must only ever hand back a
    /// picture of that one chat, even when the other file really exists.
    #[test]
    fn only_pictures_of_this_chat_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        put(app, "attachments/chat-a/ab12cd34-0-lake.jpg", b"jpeg");
        put(app, "attachments/chat-a/ab12cd34-1-notes.txt", b"secret notes");
        put(app, "attachments/chat-b/ef56ab78-0-desk.png", b"png");
        put(app, "attachments/chat-a/sub/x.png", b"png");
        put(app, "secret.png", b"png");

        let ok = read_attachment(app, "chat-a", "attachments/chat-a/ab12cd34-0-lake.jpg").unwrap();
        assert_eq!(ok.mime, "image/jpeg");
        assert_eq!(ok.name, "ab12cd34-0-lake.jpg");

        for bad in [
            "attachments/chat-a/ab12cd34-1-notes.txt", // not a picture
            "attachments/chat-b/ef56ab78-0-desk.png",  // another chat's picture
            "attachments/chat-a/../chat-b/ef56ab78-0-desk.png",
            "attachments/chat-a/../../secret.png",
            "attachments/chat-a/sub/x.png",
            "secret.png",
            "/etc/passwd.png",
            "attachments/chat-a/",
        ] {
            assert!(read_attachment(app, "chat-a", bad).is_err(), "{bad} should be refused");
        }
        // A chat id that tries to walk out is refused too.
        assert!(read_attachment(app, "..", "attachments/../secret.png").is_err());
    }
}

/// Keeps stored messages' files as they are on disk and refuses any other file reference that is not a plain
/// attachment of this chat, so a client can't make the host read arbitrary files.
fn sanitize_file_parts(chat: &mut Chat, stored: Option<&Chat>) -> Result<()> {
    let chat_id = chat.id.clone();
    for msg in chat
        .messages
        .iter_mut()
        .chain(chat.other_messages.iter_mut())
    {
        let old: Vec<&Part> = stored
            .and_then(|c| arena(c).find(|m| m.id == msg.id))
            .map(|m| {
                m.parts
                    .iter()
                    .filter(|p| !matches!(p, Part::Text { .. }))
                    .collect()
            })
            .unwrap_or_default();
        let mut n = 0;
        for part in &mut msg.parts {
            if matches!(part, Part::Text { .. }) {
                continue;
            }
            let prev = old.get(n).copied();
            n += 1;
            if let Some(prev) = prev {
                if std::mem::discriminant(prev) == std::mem::discriminant(&*part) {
                    *part = prev.clone();
                    continue;
                }
            }
            let file = match part {
                Part::Image { file, .. } | Part::Document { file, .. } => file.as_str(),
                Part::Text { .. } | Part::ToolCall { .. } | Part::ToolResult { .. } => continue,
            };
            if !valid_attachment_path(&chat_id, file) {
                return Err(OnyxError::Invalid(
                    "A file in this chat points somewhere it shouldn't, so the chat wasn't saved."
                        .into(),
                ));
            }
        }
    }
    Ok(())
}

/// Deletes a chat and the files sent in it.
pub fn delete_chat(app: &Path, id: &str) -> Result<()> {
    check_id(id)?;
    // Under the write lock, so a reply that is saving right now either finishes first (and is removed with the
    // chat) or finds the chat deleted and writes nothing.
    let _w = write_lock();
    deleted_chats().insert(chat_file(app, id));
    match std::fs::remove_file(chat_file(app, id)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let files = chats_dir(app).join("attachments").join(id);
    if files.is_dir() {
        std::fs::remove_dir_all(files)?;
    }
    crate::search::remove_chat(app, id);
    Ok(())
}

// ---------- export ----------

/// How to export a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExportFormat {
    /// A Markdown file.
    Markdown,
    /// A print-friendly page (used to make the PDF; pictures are inside it).
    Html,
}

/// A chat turned into a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedChat {
    pub file_name: String,
    pub mime: String,
    pub content: String,
}

fn who(m: &Message) -> String {
    match m.role {
        Role::User => "You".into(),
        Role::System => "Instructions".into(),
        Role::Tool => "Tool results".into(),
        Role::Assistant => match &m.model {
            Some(model) if !model.model.is_empty() => format!("Assistant ({})", model.model),
            _ => "Assistant".into(),
        },
    }
}

fn attachment_name(file: &str) -> &str {
    file.rsplit('/').next().unwrap_or(file)
}

/// The chat as Markdown (the branch being shown). Pictures and files are listed by name only.
pub fn chat_to_markdown(chat: &Chat) -> String {
    let mut out = format!("# {}\n\n", chat.title.replace('\n', " "));
    for m in &chat.messages {
        out.push_str(&format!("## {}\n\n", who(m)));
        for p in &m.parts {
            match p {
                Part::Text { text } => out.push_str(&format!("{}\n\n", text.trim_end())),
                Part::Image { file, .. } => {
                    out.push_str(&format!("_[Picture: {}]_\n\n", attachment_name(file)))
                }
                Part::Document { name, .. } => out.push_str(&format!("_[File: {name}]_\n\n")),
                Part::ToolCall { summary, .. } => out.push_str(&format!("_[Tool: {summary}]_\n\n")),
                Part::ToolResult { status, .. } => {
                    out.push_str(&format!("_[Tool result: {status}]_\n\n"))
                }
            }
        }
    }
    out
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Escaped text where ``` fenced blocks become code blocks and everything else keeps its line breaks.
fn html_text(text: &str) -> String {
    let mut out = String::new();
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            out.push_str(if in_code { "</pre>" } else { "<pre>" });
            in_code = !in_code;
            continue;
        }
        out.push_str(&esc(line));
        out.push_str(if in_code { "\n" } else { "<br>" });
    }
    if in_code {
        out.push_str("</pre>");
    }
    out
}

/// The chat as a self-contained, print-friendly page: light colours, pictures embedded, files by name.
pub fn chat_to_html(app: &Path, chat: &Chat) -> String {
    let mut body = String::new();
    for m in &chat.messages {
        body.push_str(&format!(
            "<section class=\"{}\"><h2>{}</h2>",
            match m.role {
                Role::User => "user",
                _ => "other",
            },
            esc(&who(m))
        ));
        for p in &m.parts {
            match p {
                Part::Text { text } => body.push_str(&format!("<p>{}</p>", html_text(text))),
                Part::Image { file, mime } => {
                    let shown = matches!(
                        mime.as_str(),
                        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
                    );
                    match read_inside_chats(app, file) {
                        Ok(bytes) if shown => body.push_str(&format!(
                            "<img alt=\"{}\" src=\"data:{};base64,{}\">",
                            esc(attachment_name(file)),
                            mime,
                            b64(&bytes)
                        )),
                        _ => body.push_str(&format!(
                            "<p class=\"file\">[Picture: {}]</p>",
                            esc(attachment_name(file))
                        )),
                    }
                }
                Part::Document { name, .. } => {
                    body.push_str(&format!("<p class=\"file\">[File: {}]</p>", esc(name)))
                }
                Part::ToolCall { summary, .. } => {
                    body.push_str(&format!("<p class=\"file\">[Tool: {}]</p>", esc(summary)))
                }
                Part::ToolResult { status, .. } => {
                    body.push_str(&format!("<p class=\"file\">[Tool result: {}]</p>", esc(status)))
                }
            }
        }
        body.push_str("</section>");
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{t}</title><style>\
         body{{font:14px/1.5 Inter,system-ui,sans-serif;color:#1c1917;background:#fff;max-width:760px;margin:24px auto;padding:0 16px}}\
         h1{{font-size:22px}}h2{{font-size:12px;text-transform:uppercase;letter-spacing:.06em;color:#78716c;margin:0 0 4px}}\
         section{{margin:0 0 16px;padding:10px 14px;border-left:3px solid #d6d3d1;break-inside:avoid-page}}\
         section.user{{border-left-color:#ff7900;background:#fafaf9}}p{{margin:0 0 8px}}\
         pre{{background:#f5f5f4;padding:8px;border-radius:6px;white-space:pre-wrap;word-break:break-word;font:12px/1.4 ui-monospace,monospace}}\
         img{{max-width:100%;max-height:420px;display:block;margin:6px 0}}.file{{color:#78716c;font-style:italic}}\
         @media print{{body{{margin:0}}}}</style></head><body><h1>{t}</h1>{body}</body></html>",
        t = esc(&chat.title),
        body = body
    )
}

/// The shown branch of a chat as a file (name, type and content).
pub fn export_chat(app: &Path, id: &str, format: ExportFormat) -> Result<ExportedChat> {
    let chat = get_chat(app, id)?;
    let base = safe_name(&chat.title);
    let base = base.trim_end_matches('.');
    let base = if base.is_empty() { "chat" } else { base };
    Ok(match format {
        ExportFormat::Markdown => ExportedChat {
            file_name: format!("{base}.md"),
            mime: "text/markdown".into(),
            content: chat_to_markdown(&chat),
        },
        ExportFormat::Html => ExportedChat {
            file_name: format!("{base}.html"),
            mime: "text/html".into(),
            content: chat_to_html(app, &chat),
        },
    })
}

// ---------- projects ----------

fn projects_file(app: &Path) -> PathBuf {
    chats_dir(app).join("projects.json")
}

/// All projects.
pub fn list_projects(app: &Path) -> Result<Vec<Project>> {
    Ok(load_json::<ProjectsFile>(&projects_file(app))?.projects)
}

/// Saves a project (an empty id makes a new one). The file list is kept as stored: files change only through
/// [`add_project_file`] and [`remove_project_file`].
pub fn save_project(app: &Path, mut project: Project) -> Result<Project> {
    let mut file: ProjectsFile = load_json(&projects_file(app))?;
    if project.id.is_empty() {
        project.id = new_id();
        project.created_at = now();
        project.files = Vec::new();
    } else {
        check_id(&project.id)?;
        match file.projects.iter().find(|p| p.id == project.id) {
            Some(old) => {
                project.files = old.files.clone();
                project.created_at = old.created_at.clone();
            }
            None => {
                project.files = Vec::new();
                if project.created_at.is_empty() {
                    project.created_at = now();
                }
            }
        }
    }
    file.projects.retain(|p| p.id != project.id);
    file.projects.push(project.clone());
    save_json(&projects_file(app), &file)?;
    Ok(project)
}

/// Deletes a project and its files; its chats stay, outside any project.
pub fn delete_project(app: &Path, id: &str) -> Result<()> {
    check_id(id)?;
    let mut file: ProjectsFile = load_json(&projects_file(app))?;
    file.projects.retain(|p| p.id != id);
    save_json(&projects_file(app), &file)?;
    let dir = chats_dir(app).join("files").join(id);
    if dir.is_dir() {
        std::fs::remove_dir_all(dir)?;
    }
    for s in list_chats(app)? {
        if s.project_id.as_deref() == Some(id) {
            let mut chat = get_chat(app, &s.id)?;
            chat.project_id = None;
            // Not `save_chat_exact`: this copy was read before the lock, so an answer saved meanwhile must stay shown.
            save_chat(app, chat)?;
        }
    }
    Ok(())
}

/// Adds a file (base64) to a project.
pub fn add_project_file(
    app: &Path,
    project_id: &str,
    name: &str,
    data_b64: &str,
) -> Result<Project> {
    check_id(project_id)?;
    let mut file: ProjectsFile = load_json(&projects_file(app))?;
    let project = file
        .projects
        .iter_mut()
        .find(|p| p.id == project_id)
        .ok_or_else(|| OnyxError::NotFound("That project doesn't exist any more.".into()))?;
    let name = safe_name(name);
    let bytes = unb64(data_b64)?;
    let rel = format!("files/{project_id}/{name}");
    let abs = chats_dir(app).join(&rel);
    std::fs::create_dir_all(abs.parent().expect("has parent"))?;
    std::fs::write(&abs, &bytes)?;
    project.files.retain(|f| f.name != name);
    project.files.push(ProjectFile {
        name,
        path: rel,
        size: bytes.len() as u64,
    });
    let out = project.clone();
    save_json(&projects_file(app), &file)?;
    Ok(out)
}

/// Removes a file from a project.
pub fn remove_project_file(app: &Path, project_id: &str, name: &str) -> Result<Project> {
    check_id(project_id)?;
    let mut file: ProjectsFile = load_json(&projects_file(app))?;
    let project = file
        .projects
        .iter_mut()
        .find(|p| p.id == project_id)
        .ok_or_else(|| OnyxError::NotFound("That project doesn't exist any more.".into()))?;
    if let Some(f) = project.files.iter().find(|f| f.name == name) {
        let _ = std::fs::remove_file(chats_dir(app).join(&f.path));
    }
    project.files.retain(|f| f.name != name);
    let out = project.clone();
    save_json(&projects_file(app), &file)?;
    Ok(out)
}

// ---------- building the request ----------

/// Reads a file under the chats folder; anything that resolves outside it is refused.
fn read_inside_chats(app: &Path, rel: &str) -> std::io::Result<Vec<u8>> {
    let root = std::fs::canonicalize(chats_dir(app))?;
    let full = std::fs::canonicalize(chats_dir(app).join(rel))?;
    if !full.starts_with(&root) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "outside the chats folder",
        ));
    }
    std::fs::read(full)
}

fn file_part(app: &Path, rel: &str, name: &str, mime: &str, image: bool) -> WirePart {
    match read_inside_chats(app, rel) {
        Ok(bytes) if image => WirePart::Image {
            name: name.into(),
            mime: mime.into(),
            data: b64(&bytes),
        },
        Ok(bytes) => WirePart::Document {
            name: name.into(),
            mime: mime.into(),
            data: b64(&bytes),
        },
        Err(_) => WirePart::Text(format!("[file {name} is missing from this computer]")),
    }
}

/// Turns a chat into the neutral request: project instructions first, project files on the first user message,
/// then the whole history. Pictures become a note when the target cannot read images.
pub fn build_wire(
    app: &Path,
    chat: &Chat,
    project: Option<&Project>,
    reads_images: bool,
) -> Vec<WireMessage> {
    build_wire_with(app, chat, project, None, reads_images)
}

/// Like [`build_wire`], with the chat's own saved instruction added as a second system message after the
/// project's.
pub fn build_wire_with(
    app: &Path,
    chat: &Chat,
    project: Option<&Project>,
    instruction: Option<&str>,
    reads_images: bool,
) -> Vec<WireMessage> {
    let mut out = Vec::new();
    if let Some(p) = project.filter(|p| !p.instructions.trim().is_empty()) {
        out.push(WireMessage::text(WireRole::System, p.instructions.clone()));
    }
    if let Some(t) = instruction.filter(|t| !t.trim().is_empty()) {
        out.push(WireMessage::text(WireRole::System, t.to_string()));
    }
    let mut first_user = true;
    let mut pending: Vec<(String, String)> = Vec::new();
    for m in &chat.messages {
        let role = match m.role {
            Role::User => WireRole::User,
            Role::Assistant => WireRole::Assistant,
            Role::System => WireRole::System,
            Role::Tool => WireRole::Tool,
        };
        // A call with no result (a crash, an old chat) would make providers refuse the whole request.
        if !pending.is_empty() && m.role != Role::Tool {
            out.push(missing_results(&mut pending));
        }
        let mut parts = Vec::new();
        let mut extra = Vec::new();
        if m.role == Role::User && first_user {
            first_user = false;
            for f in project.map(|p| p.files.as_slice()).unwrap_or_default() {
                let mime = mime_for(&f.name);
                parts.push(file_part(
                    app,
                    &f.path,
                    &f.name,
                    &mime,
                    mime.starts_with("image/"),
                ));
            }
        }
        for p in &m.parts {
            let wp = match p {
                Part::Text { text } => WirePart::Text(text.clone()),
                Part::Image { file, mime } => {
                    let name = file.rsplit('/').next().unwrap_or(file);
                    file_part(app, file, name, mime, true)
                }
                Part::Document { file, name, mime } => file_part(app, file, name, mime, false),
                Part::ToolCall {
                    id,
                    name,
                    arguments,
                    thought_signature,
                    ..
                } => {
                    pending.push((id.clone(), name.clone()));
                    WirePart::ToolCall(ToolCall {
                        id: id.clone(),
                        name: name.clone(),
                        arguments: arguments.clone(),
                        thought_signature: thought_signature.clone(),
                    })
                }
                Part::ToolResult {
                    call_id,
                    name,
                    content,
                    ..
                } => {
                    pending.retain(|(i, _)| i != call_id);
                    WirePart::ToolResult {
                        call_id: call_id.clone(),
                        name: name.clone(),
                        content: content.clone(),
                    }
                }
            };
            // Pictures and PDFs a tool read come as a user message right after the results.
            if m.role == Role::Tool && matches!(p, Part::Image { .. } | Part::Document { .. }) {
                extra.push(wp);
            } else {
                parts.push(wp);
            }
        }
        out.push(WireMessage { role, parts });
        if !extra.is_empty() {
            extra.insert(0, WirePart::Text("Files the tool read:".into()));
            out.push(WireMessage {
                role: WireRole::User,
                parts: extra,
            });
        }
    }
    if !pending.is_empty() {
        out.push(missing_results(&mut pending));
    }
    if !reads_images {
        degrade_images(&mut out);
    }
    out
}

fn missing_results(pending: &mut Vec<(String, String)>) -> WireMessage {
    WireMessage {
        role: WireRole::Tool,
        parts: pending
            .drain(..)
            .map(|(call_id, name)| WirePart::ToolResult {
                call_id,
                name,
                content: "No result was recorded.".into(),
            })
            .collect(),
    }
}

fn provider_reads_images(provider: &str, model: &str) -> bool {
    provider == "local"
        || provider == "anthropic"
        || provider == "gemini"
        || guess_reads_images(model)
}

// ---------- sending ----------

/// One side of a comparison (P36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareAnswer {
    /// 0 is the chat's own model, 1 the one chosen with "Compare with…".
    pub side: u8,
    pub model: ModelRef,
    /// The saved answer, or `None` if this side gave none.
    pub message: Option<Message>,
    pub error: Option<ApiError>,
}

/// Shown under a reply written with tools on while an exact answer format is chosen: the format is not sent then.
pub const FORMAT_OFF_WITH_TOOLS: &str = "Exact answer format is off while tools are on.";

/// What a comparison produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareOutcome {
    pub user_message_id: String,
    pub answers: Vec<CompareAnswer>,
    /// The two models took turns (both are local and don't fit together).
    pub sequential: bool,
    pub note: Option<String>,
}

/// Why two local models can't be compared unless the PC keeps both ready.
pub const COMPARE_LOCAL_REFUSAL: &str = "Comparing two models on this PC needs both ready on separate graphics cards (Settings › Advanced › Keep more than one model ready).";

/// Says whether two local models are both ready on separate graphics cards.
pub type BothFit = Arc<dyn Fn(&ModelRef, &ModelRef) -> bool + Send + Sync>;

/// Callback receiving chat events.
pub type ChatEmitter = Arc<dyn Fn(ChatEvent) + Send + Sync>;

/// Makes sure this PC's AI is started with the given model (a chat's model name or alias; empty for any) and has
/// finished loading, before a message is sent to it. The app sets it; without it, messages go straight out.
pub type LocalReady =
    Arc<dyn Fn(String) -> futures_util::future::BoxFuture<'static, Result<()>> + Send + Sync>;

/// Sends messages and streams answers.
pub struct ChatService {
    app: PathBuf,
    providers: Arc<ProviderService>,
    secrets: Arc<dyn SecretStore>,
    local_base: Arc<dyn Fn() -> String + Send + Sync>,
    active: Mutex<HashMap<String, CancellationToken>>,
    approvals: Approvals,
    /// Where the tool settings are read from for each call (the saved file; tests swap it).
    settings_source: Arc<dyn Fn(&Path) -> ToolSettings + Send + Sync>,
    runner: Arc<dyn ToolRunner>,
    sandbox: Arc<crate::sandbox::SandboxHost>,
    mcp: Arc<McpManager>,
    both_fit: BothFit,
    local_ready: Mutex<Option<LocalReady>>,
}

struct ActiveGuard<'a> {
    svc: &'a ChatService,
    chat_id: String,
}

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        self.svc.active.lock().unwrap().remove(&self.chat_id);
    }
}

#[derive(Default)]
struct Acc {
    text: String,
    reasoning: String,
    first: Option<Instant>,
    first_reasoning: Option<Instant>,
    first_text: Option<Instant>,
    pieces: u64,
    batcher: Batcher,
}

/// Milliseconds from the first reasoning words to the first answer words, when both happened in that order.
pub(crate) fn reasoning_duration_ms(
    first_reasoning: Option<Instant>,
    first_text: Option<Instant>,
) -> Option<u64> {
    let (r, t) = (first_reasoning?, first_text?);
    (t >= r).then(|| t.duration_since(r).as_millis() as u64)
}

impl ChatService {
    /// `local_base` gives the local server's address (for example `http://127.0.0.1:8080`) when it is needed.
    pub fn new(
        app: &Path,
        providers: Arc<ProviderService>,
        secrets: Arc<dyn SecretStore>,
        local_base: Arc<dyn Fn() -> String + Send + Sync>,
    ) -> Self {
        ChatService {
            app: app.to_path_buf(),
            providers,
            mcp: Arc::new(McpManager::new(app, secrets.clone())),
            secrets,
            local_base,
            active: Mutex::new(HashMap::new()),
            approvals: Approvals::default(),
            // A settings file that can't be read counts as "everything off": the call is refused, not run.
            settings_source: Arc::new(|app| tools::load_tool_settings(app).unwrap_or_default()),
            runner: Arc::new(BuiltinTools),
            sandbox: Arc::new(crate::sandbox::SandboxHost::default()),
            local_ready: Mutex::new(None),
            both_fit: {
                let app = app.to_path_buf();
                Arc::new(move |a: &ModelRef, b: &ModelRef| {
                    crate::router::both_ready_on_separate_cards(&app, &a.model, &b.model)
                })
            },
        }
    }

    /// Replaces what runs approved tool calls (tests use this to see that nothing runs unasked).
    pub fn with_tool_runner(mut self, runner: Arc<dyn ToolRunner>) -> Self {
        self.runner = runner;
        self
    }

    /// Tells Compare whether two local models are both ready on separate graphics cards. Replaces the default,
    /// which reads the memory planner's saved plan (the models "Keep more than one model ready" keeps loaded).
    pub fn with_both_fit(
        mut self,
        f: BothFit,
    ) -> Self {
        self.both_fit = f;
        self
    }

    /// Replaces where each call reads the tool settings from (tests use this).
    #[cfg(test)]
    fn with_settings_source(mut self, f: impl Fn(&Path) -> ToolSettings + Send + Sync + 'static) -> Self {
        self.settings_source = Arc::new(f);
        self
    }

    /// The cards of this chat that are waiting for an answer right now. A screen that opens or reloads (this
    /// PC's or a paired phone's) shows them so they can still be answered.
    pub fn pending_tool_calls(&self, chat_id: &str) -> Vec<ToolEvent> {
        self.approvals.pending_for(chat_id)
    }

    /// Deletes a chat and forgets its open cards and "Always allow" choices.
    pub fn delete_chat(&self, id: &str) -> Result<()> {
        delete_chat(&self.app, id)?;
        self.approvals.forget_chat(id);
        // The folder picked for Python in that chat is no longer readable by anything.
        let _ = self.sandbox.set_folder(id, None);
        Ok(())
    }

    /// The MCP connections (P34). Managing them is a PC-only job.
    pub fn mcp(&self) -> &Arc<McpManager> {
        &self.mcp
    }

    /// The Python sandbox's PC side (P42): asks a screen to run approved code and takes the result.
    pub fn sandbox(&self) -> &Arc<crate::sandbox::SandboxHost> {
        &self.sandbox
    }

    /// The person's answer on a tool card (from this PC's screen or a paired phone).
    pub fn answer_tool_call(&self, chat_id: &str, call_id: &str, decision: Decision) -> Result<()> {
        self.approvals.answer(chat_id, call_id, decision)
    }

    /// The same, from a screen that can run Python itself: `runner` is the secret it made for this card. For a
    /// Python card, "Allow once" needs it, and only that screen is then asked (and able) to run the code.
    pub fn answer_tool_call_from(
        &self,
        chat_id: &str,
        call_id: &str,
        decision: Decision,
        runner: Option<&str>,
    ) -> Result<()> {
        self.approvals.answer_from(chat_id, call_id, decision, runner)
    }

    /// True while any chat is streaming an answer.
    pub fn is_generating(&self) -> bool {
        !self.active.lock().unwrap().is_empty()
    }

    /// Stops the answer being written in this chat (what was written so far is kept).
    pub fn stop_generation(&self, chat_id: &str) {
        if let Some(t) = self.active.lock().unwrap().get(chat_id) {
            t.cancel();
        }
    }

    fn store_incoming(&self, chat_id: &str, parts: Vec<IncomingPart>) -> Result<Vec<Part>> {
        let mut out = Vec::new();
        for (i, p) in parts.into_iter().enumerate() {
            match p {
                IncomingPart::Text { text } => out.push(Part::Text { text }),
                IncomingPart::Image { name, mime, data } => {
                    let rel = self.write_attachment(chat_id, i, &name, &data)?;
                    out.push(Part::Image { file: rel, mime });
                }
                IncomingPart::Document { name, mime, data } => {
                    let rel = self.write_attachment(chat_id, i, &name, &data)?;
                    out.push(Part::Document {
                        file: rel,
                        name: safe_name(&name),
                        mime,
                    });
                }
            }
        }
        Ok(out)
    }

    fn write_attachment(&self, chat_id: &str, i: usize, name: &str, data: &str) -> Result<String> {
        let rel = format!(
            "attachments/{chat_id}/{}-{i}-{}",
            &new_id()[..8],
            safe_name(name)
        );
        let abs = chats_dir(&self.app).join(&rel);
        std::fs::create_dir_all(abs.parent().expect("has parent"))?;
        std::fs::write(abs, unb64(data)?)?;
        Ok(rel)
    }

    /// Marks a chat as busy. Only one answer is written at a time per chat.
    fn begin(&self, chat_id: &str) -> Result<(CancellationToken, ActiveGuard<'_>)> {
        let token = CancellationToken::new();
        let mut active = self.active.lock().unwrap();
        if active.contains_key(chat_id) {
            return Err(OnyxError::Invalid(
                "Wait for the current answer to finish, or press Stop.".into(),
            ));
        }
        active.insert(chat_id.to_string(), token.clone());
        Ok((
            token,
            ActiveGuard {
                svc: self,
                chat_id: chat_id.to_string(),
            },
        ))
    }

    /// Adds the user's message, streams the answer from the chat's model and saves it.
    /// Events go to `emit` (batched, at most one per 50 ms). Returns the saved answer.
    pub async fn send_message(
        &self,
        chat_id: &str,
        parts: Vec<IncomingPart>,
        options: ChatOptions,
        emit: ChatEmitter,
    ) -> Result<Message> {
        let mut chat = load_full(&self.app, chat_id)?;
        let (token, _guard) = self.begin(chat_id)?;

        let stored = self.store_incoming(chat_id, parts)?;
        if stored.is_empty() {
            return Err(OnyxError::Invalid("Type a message first.".into()));
        }
        if chat.messages.iter().all(|m| m.role != Role::User)
            && (chat.title.trim().is_empty() || chat.title == "New chat")
        {
            let first_text = stored
                .iter()
                .find_map(|p| {
                    if let Part::Text { text } = p {
                        Some(text.as_str())
                    } else {
                        None
                    }
                })
                .unwrap_or("");
            chat.title = title_from(first_text);
        }
        let parent_id = chat.messages.last().map(|m| m.id.clone());
        chat.messages.push(Message {
            id: new_id(),
            role: Role::User,
            parts: stored,
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: now(),
            parent_id,
            siblings: Vec::new(),
            note: None,
        });
        save_chat_exact(&self.app, chat)?;
        self.generate(chat_id, options, emit, token).await
    }

    /// Edits one of your own messages: the new wording starts a new branch from that point and the answer is
    /// written again. The old wording, its answers and everything after it stay as another branch.
    /// Pictures and files of the old message carry over.
    pub async fn edit_message(
        &self,
        chat_id: &str,
        message_id: &str,
        text: &str,
        options: ChatOptions,
        emit: ChatEmitter,
    ) -> Result<Message> {
        let mut chat = load_full(&self.app, chat_id)?;
        let (token, _guard) = self.begin(chat_id)?;
        let old = find_message(&chat, message_id)
            .filter(|m| m.role == Role::User)
            .cloned()
            .ok_or_else(|| OnyxError::Invalid("Only your own messages can be edited.".into()))?;
        let mut parts: Vec<Part> = old
            .parts
            .iter()
            .filter(|p| !matches!(p, Part::Text { .. }))
            .cloned()
            .collect();
        if !text.trim().is_empty() {
            parts.insert(
                0,
                Part::Text {
                    text: text.to_string(),
                },
            );
        }
        if parts.is_empty() {
            return Err(OnyxError::Invalid("Type a message first.".into()));
        }
        let new = Message {
            id: new_id(),
            role: Role::User,
            parts,
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: now(),
            parent_id: old.parent_id.clone(),
            siblings: Vec::new(),
            note: None,
        };
        let mut ids = match &old.parent_id {
            Some(p) => ids_to(&chat, p).unwrap_or_default(),
            None => Vec::new(),
        };
        ids.push(new.id.clone());
        chat.other_messages.push(new);
        set_path(&mut chat, &ids);
        save_chat_exact(&self.app, chat)?;
        self.generate(chat_id, options, emit, token).await
    }

    /// Writes another answer to the same question: a new alternative at that spot. The earlier answer (and
    /// anything that followed it) stays as another branch. If no answer comes, the earlier branch is shown again.
    pub async fn regenerate(
        &self,
        chat_id: &str,
        message_id: &str,
        options: ChatOptions,
        emit: ChatEmitter,
    ) -> Result<Message> {
        let mut chat = load_full(&self.app, chat_id)?;
        let (token, _guard) = self.begin(chat_id)?;
        // "Try again" under a failed reply: the shown branch ends with your own message and no answer, so that
        // message is simply answered (nothing is replaced).
        if chat.messages.last().is_some_and(|m| m.id == message_id && m.role == Role::User) {
            return self.generate(chat_id, options, emit, token).await;
        }
        let old = find_message(&chat, message_id)
            .filter(|m| m.role == Role::Assistant)
            .cloned()
            .ok_or_else(|| OnyxError::Invalid("Only answers can be written again.".into()))?;
        let parent = old
            .parent_id
            .clone()
            .ok_or_else(|| OnyxError::Invalid("There is no question to answer again.".into()))?;
        let ids = ids_to(&chat, &parent).ok_or_else(|| {
            OnyxError::NotFound("That message isn't in this chat any more.".into())
        })?;
        set_path(&mut chat, &ids);
        save_chat_exact(&self.app, chat)?;
        let result = self.generate(chat_id, options, emit, token).await;
        let answered = load_full(&self.app, chat_id)
            .map(|c| c.messages.last().is_some_and(|m| m.role == Role::Assistant))
            .unwrap_or(true);
        if !answered {
            // Nothing came back: put the earlier answer back on screen.
            let _w = write_lock();
            if let Ok(mut c) = load_full(&self.app, chat_id) {
                if show_message(&mut c, message_id).is_ok() {
                    let _ = write_full(&self.app, &mut c);
                }
            }
        }
        result
    }

    /// Streams the answer to the last message of the shown branch and saves it as a new message after it.
    /// When the AI asks to use a tool, the person is asked, the tool runs, and the AI carries on (at most
    /// [`tools::MAX_TOOL_CALLS`] calls per reply). Returns the last message written.
    async fn generate(
        &self,
        chat_id: &str,
        options: ChatOptions,
        emit: ChatEmitter,
        token: CancellationToken,
    ) -> Result<Message> {
        self.set_reply_error(chat_id, None);
        let result = self.generate_inner(chat_id, options, emit, token).await;
        if let Err(e) = &result {
            // A reply that ends in an error leaves a saved, visible explanation under the message it answered
            // (the live event alone is lost when the screen reloads the chat).
            if !matches!(e, OnyxError::Cancelled) {
                let after = load_full(&self.app, chat_id)
                    .ok()
                    .and_then(|c| c.messages.last().map(|m| m.id.clone()));
                self.set_reply_error(chat_id, Some(reply_error_for(e, after)));
            }
        }
        result
    }

    /// Saves (or clears) why the last reply failed. A chat that is gone is ignored.
    fn set_reply_error(&self, chat_id: &str, err: Option<ReplyError>) {
        if let Ok(mut chat) = load_full(&self.app, chat_id) {
            if chat.reply_error != err {
                chat.reply_error = err;
                let _ = save_chat_exact(&self.app, chat);
            }
        }
    }

    async fn generate_inner(
        &self,
        chat_id: &str,
        options: ChatOptions,
        emit: ChatEmitter,
        token: CancellationToken,
    ) -> Result<Message> {
        let chat = load_full(&self.app, chat_id)?;
        let model_ref = chat.model.clone();
        let (provider, key, model_name) = self.resolve_model_or_stop(&model_ref, &token).await?;
        // Tools are offered only when this PC's own settings and the chat's switch are both on.
        let settings = if options.use_tools {
            tools::load_tool_settings(&self.app)?
        } else {
            ToolSettings::default()
        };
        self.reply_loop(
            provider.as_ref(),
            &key,
            &model_name,
            &model_ref,
            chat_id,
            options,
            settings,
            emit,
            token,
        )
        .await
    }

    /// Sets how a message to this PC's AI first makes sure it is started and loaded.
    pub fn set_local_ready(&self, f: LocalReady) {
        *self.local_ready.lock().unwrap() = Some(f);
    }

    /// [`Self::resolve_model`], given up at once when Stop is pressed (starting this PC's AI can take minutes).
    async fn resolve_model_or_stop(
        &self,
        model_ref: &ModelRef,
        token: &CancellationToken,
    ) -> Result<(Box<dyn Provider>, String, String)> {
        tokio::select! {
            r = self.resolve_model(model_ref) => r,
            _ = token.cancelled() => Err(OnyxError::Cancelled),
        }
    }

    /// Finds the provider, key and model name for a model (starting point of every answer).
    async fn resolve_model(&self, model_ref: &ModelRef) -> Result<(Box<dyn Provider>, String, String)> {
        if model_ref.provider == "local" {
            // A stopped or still-loading AI would refuse the connection ("error sending request"): start it with
            // this chat's model and wait for it first.
            let ready = self.local_ready.lock().unwrap().clone();
            if let Some(ready) = ready {
                ready(model_ref.model.clone()).await?;
            }
            let p = Local::new(&(self.local_base)());
            let key = self.secrets.get(BASALT_KEY_ACCOUNT).unwrap_or_default();
            let name = if model_ref.model.is_empty() {
                p.list_models(&key)
                    .await?
                    .into_iter()
                    .next()
                    .map(|m| m.id)
                    .ok_or_else(|| OnyxError::Server("Your AI isn't running. Start it first.".into()))?
            } else {
                model_ref.model.clone()
            };
            Ok((Box::new(p), key, name))
        } else {
            let (p, key) = self.providers.resolve(&model_ref.provider)?;
            Ok((p, key, model_ref.model.clone()))
        }
    }

    /// **Compare (P36).** Sends your message to the chat's model and to `other` at the same time (one after
    /// the other only for a cloud model; two local models are compared only when both are ready on separate
    /// graphics cards, and answer at once). Both answers are saved as
    /// two answers to the same message, the chat's own model shown, the other kept as an alternative; choosing
    /// "Keep this one" is `select_branch` on the answer you want. No tools are used while comparing.
    pub async fn compare_message(
        &self,
        chat_id: &str,
        parts: Vec<IncomingPart>,
        other: ModelRef,
        options: ChatOptions,
        emit: ChatEmitter,
    ) -> Result<CompareOutcome> {
        let mut chat = load_full(&self.app, chat_id)?;
        let (token, _guard) = self.begin(chat_id)?;
        let first = chat.model.clone();
        if first == other {
            return Err(OnyxError::Invalid("Pick a different model to compare with.".into()));
        }
        if first.provider == "local" && other.provider == "local" && !(self.both_fit)(&first, &other) {
            return Err(OnyxError::Invalid(COMPARE_LOCAL_REFUSAL.into()));
        }
        let stored = self.store_incoming(chat_id, parts)?;
        if stored.is_empty() {
            return Err(OnyxError::Invalid("Type a message first.".into()));
        }
        if chat.messages.iter().all(|m| m.role != Role::User)
            && (chat.title.trim().is_empty() || chat.title == "New chat")
        {
            let t = stored.iter().find_map(|p| if let Part::Text { text } = p { Some(text.as_str()) } else { None });
            chat.title = title_from(t.unwrap_or(""));
        }
        let user_id = new_id();
        let parent_id = chat.messages.last().map(|m| m.id.clone());
        chat.messages.push(Message {
            id: user_id.clone(),
            role: Role::User,
            parts: stored,
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: now(),
            parent_id,
            siblings: Vec::new(),
            note: None,
        });
        save_chat_exact(&self.app, chat)?;

        let models = [first, other];
        let mut resolved = Vec::new();
        for m in &models {
            resolved.push(self.resolve_model_or_stop(m, &token).await);
        }
        let chat = load_full(&self.app, chat_id)?;
        let project = match &chat.project_id {
            Some(id) => list_projects(&self.app)?.into_iter().find(|p| &p.id == id),
            None => None,
        };
        let instruction = chat.instruction_id.as_deref().and_then(|id| crate::instructions::get(&self.app, id));
        let mut opts = options.clone();
        opts.tools = Vec::new();
        opts.response_format = crate::answer_format::load(&self.app).ok().and_then(|f| f.to_request());
        let wire_for = |m: &ModelRef| {
            build_wire_with(
                &self.app,
                &chat,
                project.as_ref(),
                instruction.as_ref().map(|i| i.text.as_str()),
                provider_reads_images(&m.provider, &m.model),
            )
        };
        let run = |side: u8| {
            let (model, resolved, wire) = (&models[side as usize], &resolved[side as usize], wire_for(&models[side as usize]));
            let (opts, emit, token, user_id) = (&opts, &emit, &token, &user_id);
            async move {
                match resolved {
                    Ok((p, key, name)) => self.compare_side(side, p.as_ref(), key, name, model, &wire, opts, chat_id, user_id, emit, token).await,
                    Err(e) => {
                        let err = ApiError::from(e);
                        emit(ChatEvent {
                            chat_id: chat_id.into(),
                            message_id: String::new(),
                            delta: String::new(),
                            reasoning_delta: String::new(),
                            done: true,
                            stats: None,
                            error: Some(err),
                            tool: None,
                            side: Some(side),
                        });
                        Err(OnyxError::Provider(e.message()))
                    }
                }
            }
        };
        let (a, b) = tokio::join!(run(0), run(1));
        let results: Vec<std::result::Result<Message, OnyxError>> = vec![a, b];

        // Save: the chat's own model's answer is shown (or the other one if it gave none), the other is kept beside
        // it. If the screen or another device moved the chat to another branch meanwhile, both answers stay with
        // their question as alternatives and the branch the person moved to is left as it was.
        let mut chat = load_full(&self.app, chat_id)?;
        let mut shown = chat.messages.last().map(|m| m.id.as_str()) != Some(user_id.as_str());
        let mut answers = Vec::new();
        for (side, r) in results.into_iter().enumerate() {
            match r {
                Ok(m) => {
                    if shown {
                        chat.other_messages.push(m.clone());
                    } else {
                        chat.messages.push(m.clone());
                        shown = true;
                    }
                    answers.push(CompareAnswer { side: side as u8, model: models[side].clone(), message: Some(m), error: None });
                }
                Err(OnyxError::Cancelled) => {
                    answers.push(CompareAnswer { side: side as u8, model: models[side].clone(), message: None, error: None });
                }
                Err(e) => answers.push(CompareAnswer {
                    side: side as u8,
                    model: models[side].clone(),
                    message: None,
                    error: Some(ApiError::from(e)),
                }),
            }
        }
        save_chat_exact(&self.app, chat)?;
        Ok(CompareOutcome {
            user_message_id: user_id,
            answers,
            // Two local models are only compared when both are ready, so they never take turns.
            sequential: false,
            note: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn compare_side(
        &self,
        side: u8,
        provider: &dyn Provider,
        key: &str,
        model_name: &str,
        model_ref: &ModelRef,
        wire: &[WireMessage],
        opts: &ChatOptions,
        chat_id: &str,
        parent: &str,
        emit: &ChatEmitter,
        token: &CancellationToken,
    ) -> std::result::Result<Message, OnyxError> {
        let message_id = new_id();
        let started = Instant::now();
        let acc = Mutex::new(Acc::default());
        let event = |d: Delta, done: bool, stats: Option<Stats>, error: Option<ApiError>| ChatEvent {
            chat_id: chat_id.into(),
            message_id: message_id.clone(),
            delta: d.text,
            reasoning_delta: d.reasoning,
            done,
            stats,
            error,
            tool: None,
            side: Some(side),
        };
        let result = provider
            .stream_chat(key, model_name, wire, opts, &|d: Delta| {
                let ready = {
                    let mut a = acc.lock().unwrap();
                    a.first.get_or_insert_with(Instant::now);
                    a.pieces += 1;
                    if !d.reasoning.is_empty() {
                        a.first_reasoning.get_or_insert_with(Instant::now);
                    }
                    if !d.text.is_empty() {
                        a.first_text.get_or_insert_with(Instant::now);
                    }
                    a.text.push_str(&d.text);
                    a.reasoning.push_str(&d.reasoning);
                    a.batcher.push(d)
                };
                if let Some(d) = ready {
                    emit(event(d, false, None, None));
                }
            }, token)
            .await;
        let (rest, text, reasoning, first, pieces, reasoning_ms) = {
            let mut a = acc.lock().unwrap();
            (
                a.batcher.flush(),
                std::mem::take(&mut a.text),
                std::mem::take(&mut a.reasoning),
                a.first,
                a.pieces,
                reasoning_duration_ms(a.first_reasoning, a.first_text),
            )
        };
        let tokens = match &result {
            Ok(o) => o.tokens.unwrap_or(pieces),
            Err(_) => pieces,
        };
        let stats = first.map(|f| Stats {
            tokens,
            tok_s: tokens as f64 / f.elapsed().as_secs_f64().max(0.001),
            ttft_s: f.duration_since(started).as_secs_f64(),
        });
        let failure = match &result {
            Err(e) if !matches!(e, OnyxError::Cancelled) => {
                Some(ApiError::from(e))
            }
            _ => None,
        };
        emit(event(rest.unwrap_or_default(), true, stats.clone(), failure));
        if let Err(e) = result {
            if text.is_empty() {
                return Err(e);
            }
        }
        if text.is_empty() && reasoning.is_empty() {
            return Err(OnyxError::Provider("The model sent back an empty answer.".into()));
        }
        Ok(Message {
            id: message_id,
            role: Role::Assistant,
            parts: vec![Part::Text { text }],
            model: Some(model_ref.clone()),
            stats,
            reasoning: (!reasoning.is_empty()).then_some(reasoning),
            reasoning_ms,
            created_at: now(),
            parent_id: Some(parent.to_string()),
            siblings: Vec::new(),
            note: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn reply_loop(
        &self,
        provider: &dyn Provider,
        key: &str,
        model_name: &str,
        model_ref: &ModelRef,
        chat_id: &str,
        options: ChatOptions,
        settings: ToolSettings,
        emit: ChatEmitter,
        token: CancellationToken,
    ) -> Result<Message> {
        let mut used = 0usize;
        // The last tool round this reply wrote (its question and its results), so the loop notices when the
        // screen or another device moved the chat to another branch in the meantime.
        let mut last_round: Option<(Message, String)> = None;
        // P34: tools of MCP connections (read from the saved lists; nothing is started here).
        let mcp_tools: Vec<ExposedTool> = if options.use_tools { self.mcp.offered() } else { Vec::new() };
        // P36: the exact answer format chosen in Settings > Advanced (this PC's own setting).
        let response_format = crate::answer_format::load(&self.app).ok().and_then(|f| f.to_request());
        loop {
            let chat = load_full(&self.app, chat_id)?;
            let leaf_id = chat.messages.last().map(|m| m.id.clone());
            if let Some((ask, results_id)) = &last_round {
                if leaf_id.as_ref() != Some(results_id) {
                    // Carrying on would answer with another branch's history: end the reply here.
                    emit(ChatEvent {
                        chat_id: chat_id.into(),
                        message_id: ask.id.clone(),
                        delta: String::new(),
                        reasoning_delta: String::new(),
                        done: true,
                        stats: None,
                        error: None,
                        tool: None,
                        side: None,
                    });
                    return Ok(ask.clone());
                }
            }
            let project = match &chat.project_id {
                Some(id) => list_projects(&self.app)?.into_iter().find(|p| &p.id == id),
                None => None,
            };
            let reads_images = provider_reads_images(&model_ref.provider, &model_ref.model);
            let instruction = chat
                .instruction_id
                .as_deref()
                .and_then(|id| crate::instructions::get(&self.app, id));
            let wire = build_wire_with(
                &self.app,
                &chat,
                project.as_ref(),
                instruction.as_ref().map(|i| i.text.as_str()),
                reads_images,
            );
            let mut opts = options.clone();
            // After the last allowed call the AI is not offered tools, so it has to answer.
            opts.tools = if used < tools::MAX_TOOL_CALLS {
                let mut specs = tools::enabled_specs(&settings);
                if options.no_paid_tools {
                    specs.retain(|t| t.name != "make_picture");
                }
                specs.extend(mcp_tools.iter().map(ExposedTool::spec));
                specs
            } else {
                Vec::new()
            };
            opts.response_format = response_format.clone();

            let message_id = new_id();
            let started = Instant::now();
            let acc = Mutex::new(Acc::default());
            let emit_piece = |d: Delta| {
                emit(ChatEvent {
                    chat_id: chat_id.into(),
                    message_id: message_id.clone(),
                    delta: d.text,
                    reasoning_delta: d.reasoning,
                    done: false,
                    stats: None,
                    error: None,
                    tool: None,
                    side: None,
                });
            };
            let result = provider
                .stream_chat(
                    key,
                    model_name,
                    &wire,
                    &opts,
                    &|d: Delta| {
                        let ready = {
                            let mut a = acc.lock().unwrap();
                            if a.first.is_none() {
                                a.first = Some(Instant::now());
                            }
                            a.pieces += 1;
                            if !d.reasoning.is_empty() && a.first_reasoning.is_none() {
                                a.first_reasoning = Some(Instant::now());
                            }
                            if !d.text.is_empty() && a.first_text.is_none() {
                                a.first_text = Some(Instant::now());
                            }
                            a.text.push_str(&d.text);
                            a.reasoning.push_str(&d.reasoning);
                            a.batcher.push(d)
                        };
                        if let Some(d) = ready {
                            emit_piece(d);
                        }
                    },
                    &token,
                )
                .await;

            let (rest, text, reasoning, first, pieces, reasoning_ms) = {
                let mut a = acc.lock().unwrap();
                (
                    a.batcher.flush(),
                    std::mem::take(&mut a.text),
                    std::mem::take(&mut a.reasoning),
                    a.first,
                    a.pieces,
                    reasoning_duration_ms(a.first_reasoning, a.first_text),
                )
            };
            let calls: Vec<ToolCall> = match &result {
                Ok(o) => o.tool_calls.clone(),
                Err(_) => Vec::new(),
            };
            let tokens = match &result {
                Ok(o) => o.tokens.unwrap_or(pieces),
                Err(_) => pieces,
            };
            let failure = match &result {
                Ok(_) | Err(OnyxError::Cancelled) => None,
                Err(e) => Some(ApiError::from(e)),
            };
            let stats = first.map(|f| {
                let gen_s = f.elapsed().as_secs_f64().max(0.001);
                Stats {
                    tokens,
                    tok_s: tokens as f64 / gen_s,
                    ttft_s: f.duration_since(started).as_secs_f64(),
                }
            });
            // Tool calls count only when tools were offered. A model (or server) that still reports calls after the
            // last allowed one, or with tools off, gets no further round, so a reply can't go on forever.
            let tool_round = !calls.is_empty() && !opts.tools.is_empty();
            let finish = |delta: Delta, done: bool| ChatEvent {
                chat_id: chat_id.into(),
                message_id: message_id.clone(),
                delta: delta.text,
                reasoning_delta: delta.reasoning,
                done,
                stats: stats.clone(),
                error: failure.clone(),
                tool: None,
                side: None,
            };
            // A round that ends in tool calls is not the end of the reply: the screen keeps waiting.
            emit(finish(rest.unwrap_or_default(), !tool_round));

            if !tool_round {
                if text.is_empty() && reasoning.is_empty() {
                    return match result {
                        Err(e) => Err(e),
                        Ok(_) => Err(OnyxError::Provider(
                            "The model sent back an empty answer. Try again.".into(),
                        )),
                    };
                }
                let mut chat = load_full(&self.app, chat_id)?;
                let msg = Message {
                    id: message_id.clone(),
                    role: Role::Assistant,
                    parts: vec![Part::Text { text }],
                    model: Some(model_ref.clone()),
                    stats,
                    reasoning: (!reasoning.is_empty()).then_some(reasoning),
                    reasoning_ms,
                    created_at: now(),
                    parent_id: leaf_id.clone(),
                    siblings: Vec::new(),
                    // Providers don't take an exact format together with tools, so it was not sent: say so.
                    note: (opts.response_format.is_some() && !opts.tools.is_empty())
                        .then(|| FORMAT_OFF_WITH_TOOLS.to_string()),
                };
                if chat.messages.last().map(|m| m.id.clone()) == leaf_id {
                    chat.messages.push(msg.clone());
                } else {
                    // The screen moved to another branch while this was being written: keep it as an alternative.
                    chat.other_messages.push(msg.clone());
                }
                save_chat_exact(&self.app, chat)?;
                return match result {
                    Err(e) if !matches!(e, OnyxError::Cancelled) => Err(e),
                    _ => Ok(msg),
                };
            }

            // ----- the AI asked to use tools -----
            // At most MAX_TOOL_CALLS calls of one round are kept and run; a model that asks for more gets no
            // runnable extras stored in the chat.
            let mut calls = unique_ids(calls, &chat);
            calls.truncate(tools::MAX_TOOL_CALLS);
            let mut parts = Vec::new();
            if !text.trim().is_empty() {
                parts.push(Part::Text { text });
            }
            for c in &calls {
                let summary = describe_call(c, &settings, &mcp_tools).0;
                parts.push(Part::ToolCall {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    summary,
                    arguments: c.arguments.clone(),
                    thought_signature: c.thought_signature.clone(),
                });
            }
            let ask_msg = Message {
                id: message_id.clone(),
                role: Role::Assistant,
                parts,
                model: Some(model_ref.clone()),
                stats,
                reasoning: (!reasoning.is_empty()).then_some(reasoning),
                reasoning_ms,
                created_at: now(),
                parent_id: leaf_id.clone(),
                siblings: Vec::new(),
                note: None,
            };
            let mut chat = load_full(&self.app, chat_id)?;
            // The screen moved to another branch while this was being written: keep the question as an
            // alternative and run nothing (no card for a branch the person isn't looking at).
            let moved = chat.messages.last().map(|m| m.id.clone()) != leaf_id;
            if moved {
                chat.other_messages.push(ask_msg.clone());
            } else {
                chat.messages.push(ask_msg.clone());
            }
            save_chat_exact(&self.app, chat)?;

            let mut results: Vec<Part> = Vec::new();
            let mut stopped = moved;
            for c in &calls {
                let (status, content, attachments) = if stopped || token.is_cancelled() {
                    stopped = true;
                    (ToolStatus::Failed, "The reply was stopped.".to_string(), Vec::new())
                } else if used >= tools::MAX_TOOL_CALLS {
                    (
                        ToolStatus::Failed,
                        format!(
                            "Too many tool calls in one reply (the limit is {}).",
                            tools::MAX_TOOL_CALLS
                        ),
                        Vec::new(),
                    )
                } else {
                    used += 1;
                    match self
                        .handle_call(chat_id, &message_id, c, &mcp_tools, &emit, &token, !options.no_paid_tools)
                        .await
                    {
                        Some(r) => r,
                        None => {
                            stopped = true;
                            (ToolStatus::Failed, "The reply was stopped.".to_string(), Vec::new())
                        }
                    }
                };
                if !matches!(status, ToolStatus::Done) {
                    // Cards that never ran (refused, declined, stopped) still show how they ended.
                    emit(ChatEvent {
                        chat_id: chat_id.into(),
                        message_id: message_id.clone(),
                        delta: String::new(),
                        reasoning_delta: String::new(),
                        done: false,
                        stats: None,
                        error: None,
                        tool: Some(ToolEvent {
                            call_id: c.id.clone(),
                            name: c.name.clone(),
                            summary: describe_call(c, &settings, &mcp_tools).0,
                            arguments: c.arguments.clone(),
                            status,
                            result: Some(shorten(&content)),
                            server: describe_call(c, &settings, &mcp_tools).1,
                        }),
                        side: None,
                    });
                }
                results.push(Part::ToolResult {
                    call_id: c.id.clone(),
                    name: c.name.clone(),
                    status: status.word().into(),
                    content,
                });
                for a in attachments {
                    let image = a.mime.starts_with("image/");
                    if let Ok(rel) = self.write_bytes(chat_id, results.len(), &a.name, &a.bytes) {
                        results.push(if image {
                            Part::Image {
                                file: rel,
                                mime: a.mime,
                            }
                        } else {
                            Part::Document {
                                file: rel,
                                name: safe_name(&a.name),
                                mime: a.mime,
                            }
                        });
                    }
                }
            }
            let results_id = new_id();
            let tool_msg = Message {
                id: results_id.clone(),
                role: Role::Tool,
                parts: results,
                model: None,
                stats: None,
                reasoning: None,
                reasoning_ms: None,
                created_at: now(),
                parent_id: Some(ask_msg.id.clone()),
                siblings: Vec::new(),
                note: None,
            };
            let mut chat = load_full(&self.app, chat_id)?;
            // Results go right after their question; if the screen moved away meanwhile they stay with it.
            let on_branch = chat.messages.last().is_some_and(|m| m.id == ask_msg.id);
            if on_branch {
                chat.messages.push(tool_msg);
            } else {
                chat.other_messages.push(tool_msg);
            }
            save_chat_exact(&self.app, chat)?;
            if !on_branch || stopped || token.is_cancelled() {
                emit(ChatEvent {
                    chat_id: chat_id.into(),
                    message_id: message_id.clone(),
                    delta: String::new(),
                    reasoning_delta: String::new(),
                    done: true,
                    stats: None,
                    error: None,
                    tool: None,
                    side: None,
                });
                return Ok(ask_msg);
            }
            last_round = Some((ask_msg, results_id));
        }
    }

    /// Asks the person (unless they said "always" for this chat), then runs one call with a time limit.
    /// `None` means the reply was stopped while waiting.
    #[allow(clippy::too_many_arguments)]
    async fn handle_call(
        &self,
        chat_id: &str,
        message_id: &str,
        call: &ToolCall,
        mcp_tools: &[ExposedTool],
        emit: &ChatEmitter,
        token: &CancellationToken,
        paid_ok: bool,
    ) -> Option<(ToolStatus, String, Vec<tools::ToolAttachment>)> {
        // Read again for every call: removing a folder or turning a tool off applies to the rest of a running
        // reply, "Always allow" included.
        let settings = &(self.settings_source)(&self.app);
        let server = describe_call(call, settings, mcp_tools).1;
        let event = |status: ToolStatus, summary: &str, result: Option<String>| ChatEvent {
            chat_id: chat_id.into(),
            message_id: message_id.into(),
            delta: String::new(),
            reasoning_delta: String::new(),
            done: false,
            stats: None,
            error: None,
            tool: Some(ToolEvent {
                call_id: call.id.clone(),
                name: call.name.clone(),
                summary: summary.into(),
                arguments: call.arguments.clone(),
                status,
                result,
                server: server.clone(),
            }),
            side: None,
        };
        // An MCP connection's tool: the same card, naming the connection. Asked every time unless the person
        // chose "Allow without asking" for this one tool, or "Always allow for this chat" on an earlier card.
        if mcp_tools.iter().any(|t| t.exposed == call.name) {
            // The saved lists are read again for every call (like the built-in tools' settings above): a tool or
            // connection turned off since this reply began is not run, and a tool switched back to "Ask every
            // time" asks again, even if the AI was offered it as "Allow without asking".
            let current = self.mcp.offered();
            let Some(t) = current.iter().find(|t| t.exposed == call.name) else {
                return Some((ToolStatus::Failed, "That tool was turned off.".to_string(), Vec::new()));
            };
            let summary = t.summary(&call.arguments);
            if !t.allow_without_asking && !self.approvals.is_always(chat_id, &call.name) {
                let waiting = self.approvals.ask(chat_id, &call.id, &call.name, &summary, &call.arguments, server.clone());
                emit(event(ToolStatus::Asking, &summary, None));
                let decision = tokio::select! {
                    _ = token.cancelled() => {
                        self.approvals.forget(chat_id, &call.id);
                        return None;
                    }
                    d = waiting => d.unwrap_or(Decision::Deny),
                    // Nobody answered: counts as "Don't allow".
                    _ = tokio::time::sleep(tools::APPROVAL_TIMEOUT) => {
                        self.approvals.forget(chat_id, &call.id);
                        return Some((ToolStatus::Declined, tools::UNANSWERED.to_string(), Vec::new()));
                    }
                };
                if decision == Decision::Deny {
                    return Some((ToolStatus::Declined, tools::DECLINED.to_string(), Vec::new()));
                }
            }
            emit(event(ToolStatus::Running, &summary, None));
            let ran = tokio::select! {
                _ = token.cancelled() => return None,
                r = tools::run_with_timeout(crate::mcp::MCP_TIMEOUT + std::time::Duration::from_secs(45), self.mcp.call(t, &call.arguments)) => r,
            };
            return Some(match ran {
                Ok(out) => {
                    emit(event(ToolStatus::Done, &summary, Some(shorten(&out.text))));
                    done(out)
                }
                Err(why) => (ToolStatus::Failed, why, Vec::new()),
            });
        }
        // Checked first, with no disk access: a call that can never run is not worth a question.
        let mut prepared = match tools::prepare(call, settings) {
            Ok(p) => p,
            Err(why) => return Some((ToolStatus::Failed, why, Vec::new())),
        };
        // A picture is paid: a paired device the owner didn't allow to use the cloud models gets nothing.
        // Code and pictures are asked about every single time: "always allow" never applies to them
        // (`is_always` refuses them; every picture card shows its own cost).
        let is_picture = prepared.tool == tools::Tool::MakePicture;
        if is_picture && !paid_ok {
            return Some((ToolStatus::Failed, crate::remote::DEVICES_CLOUD_REFUSED.to_string(), Vec::new()));
        }
        if is_picture {
            // The card's cost: the checked table, or the provider's own price list (OpenRouter), before asking.
            let cost = self
                .providers
                .estimate_image(&settings.image_provider, &settings.image_model)
                .await
                .unwrap_or_else(|_| crate::images::PRICE_NOT_CONFIRMED.to_string());
            let prompt = serde_json::from_str::<serde_json::Value>(&call.arguments)
                .ok()
                .and_then(|v| v.get("prompt").and_then(|p| p.as_str().map(|p| p.trim().to_string())))
                .unwrap_or_default();
            prepared.summary = tools::picture_summary_with_cost(settings, &prompt, &cost);
        }
        if !self.approvals.is_always(chat_id, &call.name) {
            let waiting = self.approvals.ask(chat_id, &call.id, &call.name, &prepared.summary, &call.arguments, None);
            emit(event(ToolStatus::Asking, &prepared.summary, None));
            let decision = tokio::select! {
                _ = token.cancelled() => {
                    self.approvals.forget(chat_id, &call.id);
                    return None;
                }
                d = waiting => d.unwrap_or(Decision::Deny),
                // Nobody answered (a closed phone, a PC nobody is at): counts as "Don't allow".
                _ = tokio::time::sleep(tools::APPROVAL_TIMEOUT) => {
                    self.approvals.forget(chat_id, &call.id);
                    return Some((ToolStatus::Declined, tools::UNANSWERED.to_string(), Vec::new()));
                }
            };
            if decision == Decision::Deny {
                return Some((ToolStatus::Declined, tools::DECLINED.to_string(), Vec::new()));
            }
        }
        emit(event(ToolStatus::Running, &prepared.summary, None));
        let ran = if is_picture {
            tokio::select! {
                _ = token.cancelled() => return None,
                r = tools::run_with_timeout(PICTURE_TIMEOUT, self.run_picture_tool(call, settings)) => r,
            }
        } else if prepared.tool == tools::Tool::RunPython {
            // The code runs on the screen that pressed "Allow once" (its secret came with the answer); this side
            // only waits, with its own limit. Without that screen nothing runs.
            let Some(runner) = self.approvals.take_runner(chat_id, &call.id) else {
                return Some((
                    ToolStatus::Failed,
                    "Python runs on the screen that allows it, and none did.".to_string(),
                    Vec::new(),
                ));
            };
            let code = serde_json::from_str::<serde_json::Value>(&call.arguments)
                .ok()
                .and_then(|v| v.get("code").and_then(|c| c.as_str().map(String::from)))
                .unwrap_or_default();
            tokio::select! {
                _ = token.cancelled() => return None,
                r = self.sandbox.run(chat_id, &call.id, &code, &runner, crate::sandbox::REQUEST_TIMEOUT) => r,
            }
        } else {
            tokio::select! {
                _ = token.cancelled() => return None,
                r = tools::run_with_timeout(tools::TOOL_TIMEOUT, self.runner.run(call, settings)) => r,
            }
        };
        Some(match ran {
            Ok(out) => {
                emit(event(ToolStatus::Done, &prepared.summary, Some(shorten(&out.text))));
                done(out)
            }
            Err(why) => (ToolStatus::Failed, why, Vec::new()),
        })
    }

    /// The model's own request for a picture, after the person allowed it on a card.
    async fn run_picture_tool(
        &self,
        call: &ToolCall,
        settings: &ToolSettings,
    ) -> std::result::Result<ToolOutput, String> {
        let args: serde_json::Value = serde_json::from_str(call.arguments.trim()).unwrap_or_default();
        let prompt = args["prompt"].as_str().unwrap_or("").to_string();
        let img = self
            .providers
            .generate_image(&settings.image_provider, &settings.image_model, &prompt)
            .await
            .map_err(|e| e.message())?;
        let name = format!("picture.{}", image_ext(&img.mime));
        Ok(ToolOutput {
            text: "The picture was made and is attached below. It was paid for with a cloud model.".into(),
            attachment: Some(tools::ToolAttachment { name, mime: img.mime, bytes: img.bytes }),
            extra: Vec::new(),
        })
    }

    /// "Make a picture" in the chat box. The screen has already shown the cost and the person agreed. The
    /// description and the picture are added to the chat (the picture as an attachment of this chat) and the
    /// picture's message is returned. Paid; the description is sent to the cloud provider.
    pub async fn make_picture(
        &self,
        chat_id: &str,
        prompt: &str,
        provider: &str,
        model: &str,
    ) -> Result<Message> {
        let prompt = prompt.trim();
        if prompt.is_empty() {
            return Err(OnyxError::Invalid("Describe the picture first.".into()));
        }
        let (token, _guard) = self.begin(chat_id)?;
        let img = tokio::select! {
            _ = token.cancelled() => return Err(OnyxError::Cancelled),
            r = self.providers.generate_image(provider, model, prompt) => r?,
        };
        let mut chat = load_full(&self.app, chat_id)?;
        let name = format!("picture.{}", image_ext(&img.mime));
        let file = self.write_bytes(chat_id, chat.messages.len(), &name, &img.bytes)?;
        if chat.messages.iter().all(|m| m.role != Role::User)
            && (chat.title.trim().is_empty() || chat.title == "New chat")
        {
            chat.title = title_from(prompt);
        }
        let parent_id = chat.messages.last().map(|m| m.id.clone());
        let user_id = new_id();
        let ask = Message {
            id: user_id.clone(),
            role: Role::User,
            parts: vec![Part::Text { text: format!("Make a picture: {prompt}") }],
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: now(),
            parent_id,
            siblings: Vec::new(),
            note: None,
        };
        let answer = Message {
            id: new_id(),
            role: Role::Assistant,
            parts: vec![Part::Image { file, mime: img.mime }],
            model: Some(ModelRef { provider: provider.into(), model: model.into() }),
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: now(),
            parent_id: Some(user_id),
            siblings: Vec::new(),
            note: Some("Made by a paid cloud model.".into()),
        };
        chat.messages.push(ask);
        chat.messages.push(answer.clone());
        save_chat_exact(&self.app, chat)?;
        Ok(answer)
    }

    fn write_bytes(&self, chat_id: &str, i: usize, name: &str, bytes: &[u8]) -> Result<String> {
        let rel = format!(
            "attachments/{chat_id}/{}-{i}-{}",
            &new_id()[..8],
            safe_name(name)
        );
        let abs = chats_dir(&self.app).join(&rel);
        std::fs::create_dir_all(abs.parent().expect("has parent"))?;
        std::fs::write(abs, bytes)?;
        Ok(rel)
    }
}

/// How long a picture may take (the provider draws it).
const PICTURE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(170);

fn image_ext(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => "png",
    }
}

fn done(out: ToolOutput) -> (ToolStatus, String, Vec<tools::ToolAttachment>) {
    let all = out.attachment.into_iter().chain(out.extra).collect();
    (ToolStatus::Done, out.text, all)
}

/// The card's sentence for a call and the connection it comes from (if any).
fn describe_call(call: &ToolCall, settings: &ToolSettings, mcp_tools: &[ExposedTool]) -> (String, Option<String>) {
    if let Some(t) = mcp_tools.iter().find(|t| t.exposed == call.name) {
        return (t.summary(&call.arguments), Some(t.server_name.clone()));
    }
    (
        tools::prepare(call, settings)
            .map(|p| p.summary)
            .unwrap_or_else(|_| format!("Use the tool {}", call.name)),
        None,
    )
}

/// What a card shows of a result (the whole result still goes to the AI).
fn shorten(s: &str) -> String {
    if s.chars().count() <= 2000 {
        return s.to_string();
    }
    let cut: String = s.chars().take(2000).collect();
    format!("{cut}…")
}

/// Gives every call an id of its own in the whole chat. Some models leave it empty, and some (Gemini, some local
/// servers) repeat the same id every round: a card's answer is matched by its id, so a late tap on an old card
/// must never match a newer one.
fn unique_ids(calls: Vec<ToolCall>, chat: &Chat) -> Vec<ToolCall> {
    let mut seen: std::collections::HashSet<String> = arena(chat)
        .flat_map(|m| m.parts.iter())
        .filter_map(|p| match p {
            Part::ToolCall { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect();
    calls
        .into_iter()
        .map(|mut c| {
            if c.id.is_empty() || !seen.insert(c.id.clone()) {
                c.id = format!("call-{}", new_id());
                seen.insert(c.id.clone());
            }
            c
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryStore;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    pub(super) fn chat(model: ModelRef) -> Chat {
        Chat {
            id: String::new(),
            title: String::new(),
            project_id: None,
            created_at: String::new(),
            updated_at: String::new(),
            model,
            messages: vec![],
            other_messages: vec![],
            instruction_id: None,
            reply_error: None,
        }
    }

    fn service(dir: &Path, base: String) -> (ChatService, Arc<MemoryStore>) {
        let store = Arc::new(MemoryStore::default());
        let providers = Arc::new(ProviderService::new(dir, store.clone()));
        (
            ChatService::new(
                dir,
                providers,
                store.clone(),
                Arc::new(move || base.clone()),
            ),
            store,
        )
    }

    fn sse(pieces: &[&str]) -> String {
        let mut s = String::new();
        for p in pieces {
            s.push_str(&format!(
                "data: {}\n\n",
                serde_json::json!({"choices":[{"delta":{"content": p}}]})
            ));
        }
        s.push_str(
            "data: {\"choices\":[],\"usage\":{\"completion_tokens\":4}}\n\ndata: [DONE]\n\n",
        );
        s
    }

    #[test]
    fn thinking_time_runs_from_first_reasoning_to_first_answer_words() {
        let t0 = Instant::now();
        let at = |ms: u64| Some(t0 + std::time::Duration::from_millis(ms));
        assert_eq!(reasoning_duration_ms(at(100), at(2600)), Some(2500));
        assert_eq!(
            reasoning_duration_ms(None, at(5)),
            None,
            "no reasoning, no thinking time"
        );
        assert_eq!(
            reasoning_duration_ms(at(5), None),
            None,
            "stopped while still thinking"
        );
        assert_eq!(reasoning_duration_ms(at(900), at(100)), None);
    }

    #[test]
    fn old_chats_without_thinking_time_still_load_and_the_field_round_trips() {
        let old = r#"{"id":"m1","role":"assistant","parts":[{"kind":"text","text":"Hi"}],
            "model":null,"stats":null,"reasoning":"hmm","createdAt":"2026-01-01T00:00:00Z"}"#;
        let m: Message = serde_json::from_str(old).unwrap();
        assert_eq!(m.reasoning_ms, None);
        let mut with = m.clone();
        with.reasoning_ms = Some(2500);
        let json = serde_json::to_value(&with).unwrap();
        assert_eq!(json["reasoningMs"], 2500);
        assert_eq!(serde_json::from_value::<Message>(json).unwrap(), with);
    }

    fn sse_with_reasoning(thoughts: &[&str], pieces: &[&str]) -> String {
        let mut s = String::new();
        for t in thoughts {
            s.push_str(&format!(
                "data: {}\n\n",
                serde_json::json!({"choices":[{"delta":{"reasoning_content": t}}]})
            ));
        }
        s.push_str(&sse(pieces));
        s
    }

    #[tokio::test]
    async fn thinking_time_is_saved_and_survives_a_reload_and_a_model_switch() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(sse_with_reasoning(&["Let me ", "think."], &["Done."])),
            )
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, _store) = service(dir.path(), server.uri());
        let c = save_chat(dir.path(), chat(ModelRef::local("qwen4"))).unwrap();
        let emit: ChatEmitter = Arc::new(|_| {});
        let msg = svc
            .send_message(
                &c.id,
                vec![IncomingPart::Text {
                    text: "Think about it".into(),
                }],
                ChatOptions::default(),
                emit,
            )
            .await
            .unwrap();
        assert_eq!(msg.reasoning.as_deref(), Some("Let me think."));
        assert!(msg.reasoning_ms.is_some(), "thinking time is recorded");
        // A fresh read from disk (a restart) has it.
        let mut saved = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(saved.messages[1].reasoning_ms, msg.reasoning_ms);
        // Switching the chat to another provider's model keeps it.
        saved.model = ModelRef {
            provider: "openai".into(),
            model: "gpt-x".into(),
        };
        save_chat(dir.path(), saved).unwrap();
        let again = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(again.messages[1].reasoning_ms, msg.reasoning_ms);
        assert!(!svc.is_generating());
    }

    #[tokio::test]
    async fn a_message_to_this_pcs_ai_first_makes_sure_it_is_started_with_the_chats_model() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["Hi."])))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, _store) = service(dir.path(), server.uri());
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = asked.clone();
        svc.set_local_ready(Arc::new(move |m: String| {
            seen.lock().unwrap().push(m);
            Box::pin(async { Ok(()) })
        }));
        let c = save_chat(dir.path(), chat(ModelRef::local("qwen4"))).unwrap();
        let emit: ChatEmitter = Arc::new(|_| {});
        let text = |t: &str| vec![IncomingPart::Text { text: t.into() }];
        svc.send_message(&c.id, text("hello"), ChatOptions::default(), emit.clone()).await.unwrap();
        assert_eq!(*asked.lock().unwrap(), vec!["qwen4".to_string()]);
        // When it can't start (a model that won't fit), that reason is the answer, not "error sending request".
        svc.set_local_ready(Arc::new(|_| {
            Box::pin(async { Err(OnyxError::Server("This model won't run on your PC with these settings.".into())) })
        }));
        let e = svc.send_message(&c.id, text("again"), ChatOptions::default(), emit.clone()).await.unwrap_err();
        assert!(e.to_string().contains("won't run"), "{e}");
        // Stop works while it is still starting.
        svc.set_local_ready(Arc::new(|_| Box::pin(async { futures_util::future::pending::<Result<()>>().await })));
        let svc = Arc::new(svc);
        let (s2, id2) = (svc.clone(), c.id.clone());
        let sending = tokio::spawn(async move { s2.send_message(&id2, text("third"), ChatOptions::default(), emit).await });
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        svc.stop_generation(&c.id);
        let r = tokio::time::timeout(std::time::Duration::from_secs(5), sending).await.expect("Stop ends the wait").unwrap();
        assert!(r.is_err());
    }

    #[test]
    fn this_pcs_ai_unreachable_points_at_starting_it_not_at_cloud_keys() {
        let e = OnyxError::Provider("Couldn't reach Your AI: error sending request".into());
        assert_eq!(ApiError::from(e).fix.as_deref(), Some("Start your AI from the bottom-left corner, then try again."));
    }

    const RAM_STOP: &str = "engine reported RAM critical (949 MiB free < 1024 MiB hard floor): request stopped; other programs took 871 MiB since the engine was ready";

    #[test]
    fn basalts_ram_refusals_are_recognised() {
        assert_eq!(ram_stop_free_mib(RAM_STOP), Some(949));
        assert_eq!(ram_stop_free_mib("RAM low (3139 MiB free < 3161 MiB guard): request stopped"), Some(3139));
        assert_eq!(ram_stop_free_mib("RAM low (1200 MiB free < 2048 MiB guard) and the system stalls on memory (some 40%, full 5%): request stopped"), Some(1200));
        assert_eq!(ram_stop_free_mib("something else broke"), None);
        let e = reply_error_for(&OnyxError::Provider(format!("Your AI stopped the answer: {RAM_STOP}")), Some("u1".into()));
        assert_eq!(e.kind, "ram-low");
        assert_eq!(e.code, "low-memory");
        assert_eq!(e.free_mib, Some(949));
        assert_eq!(e.message, "Your PC is low on memory.");
        assert!(e.fix.as_deref().unwrap().starts_with("Only 0.9 GB of memory is free"));
        assert_eq!(e.details.as_deref(), Some(RAM_STOP));
        assert!(e.programs.is_some());
        // Anything else from the engine is a plain headline with its words behind "Show details".
        let e = reply_error_for(&OnyxError::Provider("Your AI stopped the answer: the window is discarded".into()), None);
        assert_eq!((e.kind.as_str(), e.code.as_str(), e.message.as_str()), ("other", "provider", "Your AI couldn't answer."));
        assert_eq!(e.details.as_deref(), Some("the window is discarded"));
        assert_eq!(e.free_mib, None);
    }

    #[tokio::test]
    async fn a_reply_that_fails_leaves_a_saved_error_and_a_later_success_clears_it() {
        // Basalt's refusal arrives as an error event inside the stream (after the headers) ...
        let server = MockServer::start().await;
        let body = format!("data: {}\n\ndata: [DONE]\n\n", serde_json::json!({"error":{"type":"server_error","message":RAM_STOP}}));
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        // ... or as an HTTP error before any text. The second request answers normally.
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(503).set_body_json(serde_json::json!({"error":{"type":"server_error","message":RAM_STOP}})))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["Hello!"])))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, _store) = service(dir.path(), server.uri());
        let c = save_chat(dir.path(), chat(ModelRef::local("qwen4"))).unwrap();
        let events = Arc::new(Mutex::new(Vec::<ChatEvent>::new()));
        let seen = events.clone();
        let emit: ChatEmitter = Arc::new(move |e| seen.lock().unwrap().push(e));
        let say = |t: &str| vec![IncomingPart::Text { text: t.into() }];

        let first = svc.send_message(&c.id, say("hello"), ChatOptions::default(), emit.clone()).await;
        assert!(first.is_err());
        // The command's error and the live event carry the same plain words, code and engine text.
        let api = ApiError::from(first.unwrap_err());
        assert_eq!((api.code.as_str(), api.message.as_str()), ("low-memory", "Your PC is low on memory."));
        let live = events.lock().unwrap().iter().rev().find_map(|e| e.error.clone()).expect("an error event");
        assert_eq!(live.code, "low-memory");
        assert_eq!(live.details.as_deref(), Some(RAM_STOP));
        assert!(live.programs.is_some());
        let saved = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(saved.messages.len(), 1, "only the user's message; no answer arrived");
        let err = saved.reply_error.clone().expect("the failure is saved with the chat");
        assert_eq!(err.kind, "ram-low");
        assert_eq!(err.after_message_id.as_deref(), Some(saved.messages[0].id.as_str()));
        assert_eq!(err.free_mib, Some(949));

        // The screen saving its older copy neither wipes nor invents it.
        let again = save_chat(dir.path(), saved.clone()).unwrap();
        assert_eq!(again.reply_error, Some(err.clone()));

        // The plain HTTP failure is saved too.
        let second = svc.send_message(&c.id, say("test"), ChatOptions::default(), emit.clone()).await;
        assert!(second.is_err());
        let saved = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(saved.messages.len(), 2);
        assert_eq!(saved.reply_error.as_ref().unwrap().kind, "ram-low");
        assert_eq!(saved.reply_error.unwrap().after_message_id.as_deref(), Some(saved.messages[1].id.as_str()));

        // "Try again" on the unanswered message answers it, and clears the error when it works.
        let last_id = saved.messages[1].id.clone();
        svc.regenerate(&c.id, &last_id, ChatOptions::default(), emit.clone()).await.unwrap();
        let after = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(after.messages.len(), 3);
        assert!(after.reply_error.is_none());

        // A reply that works clears it.
        svc.send_message(&c.id, say("again"), ChatOptions::default(), emit).await.unwrap();
        assert!(get_chat(dir.path(), &c.id).unwrap().reply_error.is_none());
    }

    #[test]
    fn chats_round_trip_and_list_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let a = save_chat(dir.path(), chat(ModelRef::local("q"))).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let b = save_chat(dir.path(), chat(ModelRef::local("q"))).unwrap();
        assert_ne!(a.id, b.id);
        let list = list_chats(dir.path()).unwrap();
        assert_eq!(list[0].id, b.id);
        assert_eq!(get_chat(dir.path(), &a.id).unwrap().id, a.id);
        delete_chat(dir.path(), &a.id).unwrap();
        assert!(get_chat(dir.path(), &a.id).is_err());
        assert!(get_chat(dir.path(), "../evil").is_err());
        assert_eq!(list_chats(dir.path()).unwrap().len(), 1);
    }

    #[test]
    fn projects_keep_files_and_delete_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let p = save_project(
            dir.path(),
            Project {
                id: String::new(),
                name: "Taxes".into(),
                instructions: "Be formal".into(),
                files: vec![],
                default_model: None,
                created_at: String::new(),
            },
        )
        .unwrap();
        let p = add_project_file(dir.path(), &p.id, "../notes.txt", &b64(b"hello")).unwrap();
        assert_eq!(p.files[0].name, "notes.txt");
        assert_eq!(p.files[0].size, 5);
        assert!(dir.path().join("chats").join(&p.files[0].path).exists());
        // saving the project again cannot add or drop files
        let mut edited = p.clone();
        edited.files.clear();
        edited.name = "Taxes 2026".into();
        let saved = save_project(dir.path(), edited).unwrap();
        assert_eq!(saved.files.len(), 1);
        let mut c = chat(ModelRef::local("q"));
        c.project_id = Some(p.id.clone());
        let c = save_chat(dir.path(), c).unwrap();
        delete_project(dir.path(), &p.id).unwrap();
        assert!(list_projects(dir.path()).unwrap().is_empty());
        assert!(!dir.path().join("chats/files").join(&p.id).exists());
        assert_eq!(get_chat(dir.path(), &c.id).unwrap().project_id, None);
    }

    #[test]
    fn titles_use_the_first_six_words() {
        assert_eq!(
            title_from("  how do I bake sourdough bread at home today "),
            "how do I bake sourdough bread"
        );
        assert_eq!(title_from("   "), "New chat");
    }

    #[test]
    fn request_has_instructions_first_project_files_on_first_turn_and_picture_notes() {
        let dir = tempfile::tempdir().unwrap();
        let p = save_project(
            dir.path(),
            Project {
                id: String::new(),
                name: "P".into(),
                instructions: "Be formal".into(),
                files: vec![],
                default_model: None,
                created_at: String::new(),
            },
        )
        .unwrap();
        let p = add_project_file(dir.path(), &p.id, "n.txt", &b64(b"hi")).unwrap();
        std::fs::create_dir_all(dir.path().join("chats/attachments/c")).unwrap();
        std::fs::write(dir.path().join("chats/attachments/c/cat.png"), b"png").unwrap();
        let mut c = chat(ModelRef::local("q"));
        c.messages = vec![
            Message {
                id: "1".into(),
                role: Role::User,
                parts: vec![
                    Part::Text {
                        text: "look".into(),
                    },
                    Part::Image {
                        file: "attachments/c/cat.png".into(),
                        mime: "image/png".into(),
                    },
                ],
                model: None,
                stats: None,
                reasoning: None,
                reasoning_ms: None,
                created_at: String::new(),
                parent_id: None,
                siblings: vec![],
                note: None,
            },
            Message {
                id: "2".into(),
                role: Role::Assistant,
                parts: vec![Part::Text {
                    text: "a cat".into(),
                }],
                model: None,
                stats: None,
                reasoning: None,
                reasoning_ms: None,
                created_at: String::new(),
                parent_id: None,
                siblings: vec![],
                note: None,
            },
            Message {
                id: "3".into(),
                role: Role::User,
                parts: vec![Part::Text {
                    text: "more".into(),
                }],
                model: None,
                stats: None,
                reasoning: None,
                reasoning_ms: None,
                created_at: String::new(),
                parent_id: None,
                siblings: vec![],
                note: None,
            },
        ];
        let wire = build_wire(dir.path(), &c, Some(&p), true);
        assert_eq!(wire[0], WireMessage::text(WireRole::System, "Be formal"));
        assert!(matches!(wire[1].parts[0], WirePart::Document { .. }));
        assert!(wire[1]
            .parts
            .iter()
            .any(|p| matches!(p, WirePart::Image { name, .. } if name == "cat.png")));
        assert_eq!(wire.len(), 4);
        assert!(
            wire[3].parts.iter().all(|p| matches!(p, WirePart::Text(_))),
            "project files only on the first user message"
        );
        let blind = build_wire(dir.path(), &c, Some(&p), false);
        assert!(blind[1].parts.contains(&WirePart::Text(
            "[picture: cat.png, not shown to this model]".into()
        )));
    }

    #[tokio::test]
    async fn send_streams_batches_saves_and_switches_models_with_full_history() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["Hel", "lo ", "there"])))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, store) = service(dir.path(), server.uri());
        store.set(BASALT_KEY_ACCOUNT, "share-key").unwrap();
        let c = save_chat(dir.path(), chat(ModelRef::local("qwen4"))).unwrap();
        let events = Arc::new(Mutex::new(Vec::<ChatEvent>::new()));
        let ev = events.clone();
        let emit: ChatEmitter = Arc::new(move |e| ev.lock().unwrap().push(e));
        let msg = svc
            .send_message(
                &c.id,
                vec![IncomingPart::Text {
                    text: "Say hello to my friend please now".into(),
                }],
                ChatOptions {
                    reasoning_effort: Some("high".into()),
                    temperature: None,
                    ..Default::default()
                },
                emit.clone(),
            )
            .await
            .unwrap();
        assert_eq!(
            msg.parts,
            vec![Part::Text {
                text: "Hello there".into()
            }]
        );
        assert_eq!(msg.stats.as_ref().unwrap().tokens, 4);
        let events = events.lock().unwrap().clone();
        assert!(events.last().unwrap().done && events.last().unwrap().stats.is_some());
        let streamed: String = events.iter().map(|e| e.delta.clone()).collect();
        assert_eq!(streamed, "Hello there");
        assert_eq!(events.iter().filter(|e| e.done).count(), 1);
        let saved = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(saved.title, "Say hello to my friend please");
        assert_eq!(saved.messages.len(), 2);
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(
            reqs[0]
                .headers
                .get("authorization")
                .unwrap()
                .to_str()
                .unwrap(),
            "Bearer share-key"
        );
        let sent: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!(sent["reasoning_effort"], "high");
        assert_eq!(sent["stream"], true);

        // second turn: whole history goes along
        svc.send_message(
            &c.id,
            vec![IncomingPart::Text {
                text: "And again".into(),
            }],
            ChatOptions::default(),
            emit,
        )
        .await
        .unwrap();
        let reqs = server.received_requests().await.unwrap();
        let sent: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert_eq!(sent["messages"].as_array().unwrap().len(), 3);
        assert_eq!(sent["messages"][1]["content"], "Hello there");
    }

    #[tokio::test]
    async fn pictures_reach_a_cloud_model_that_can_read_them_and_not_one_that_cannot() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["ok"])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"data":[{"id":"gpt-4o"}]})),
            )
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, _store) = service(dir.path(), "http://unused".into());
        svc.providers
            .connect_provider(
                crate::providers::ProviderKind::Openai,
                "",
                Some(&server.uri()),
                "k",
            )
            .await
            .unwrap();
        let emit: ChatEmitter = Arc::new(|_| {});
        let img = || IncomingPart::Image {
            name: "cat.png".into(),
            mime: "image/png".into(),
            data: b64(b"png"),
        };
        let c = save_chat(
            dir.path(),
            chat(ModelRef {
                provider: "openai".into(),
                model: "gpt-4o".into(),
            }),
        )
        .unwrap();
        svc.send_message(
            &c.id,
            vec![
                IncomingPart::Text {
                    text: "what".into(),
                },
                img(),
            ],
            ChatOptions::default(),
            emit.clone(),
        )
        .await
        .unwrap();
        // switch to a model that cannot see pictures
        let mut c = get_chat(dir.path(), &c.id).unwrap();
        c.model.model = "gpt-3.5-turbo".into();
        save_chat(dir.path(), c.clone()).unwrap();
        svc.send_message(
            &c.id,
            vec![IncomingPart::Text {
                text: "again".into(),
            }],
            ChatOptions::default(),
            emit,
        )
        .await
        .unwrap();
        let reqs: Vec<serde_json::Value> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "POST")
            .map(|r| serde_json::from_slice(&r.body).unwrap())
            .collect();
        assert_eq!(reqs[0]["messages"][0]["content"][1]["type"], "image_url");
        let note = reqs[1]["messages"][0]["content"].as_str().unwrap();
        assert!(
            note.starts_with("what\n\n[picture: ")
                && note.ends_with("cat.png, not shown to this model]")
        );
    }

    #[tokio::test]
    async fn stop_keeps_what_was_written() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 65536];
            let _ = s.read(&mut buf).await;
            let ev = "data: {\"choices\":[{\"delta\":{\"content\":\"Partial\"}}]}\n\n";
            let head = format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n{:x}\r\n{ev}\r\n", ev.len());
            s.write_all(head.as_bytes()).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        });
        let dir = tempfile::tempdir().unwrap();
        let (svc, _s) = service(dir.path(), base);
        let svc = Arc::new(svc);
        let c = save_chat(dir.path(), chat(ModelRef::local("m"))).unwrap();
        let got = Arc::new(Mutex::new(String::new()));
        let g = got.clone();
        let emit: ChatEmitter = Arc::new(move |e| g.lock().unwrap().push_str(&e.delta));
        let (svc2, id) = (svc.clone(), c.id.clone());
        let job = tokio::spawn(async move {
            svc2.send_message(
                &id,
                vec![IncomingPart::Text { text: "hi".into() }],
                ChatOptions::default(),
                emit,
            )
            .await
        });
        for _ in 0..100 {
            if got.lock().unwrap().contains("Partial") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        svc.stop_generation(&c.id);
        let msg = job.await.unwrap().unwrap();
        assert_eq!(
            msg.parts,
            vec![Part::Text {
                text: "Partial".into()
            }]
        );
        assert_eq!(get_chat(dir.path(), &c.id).unwrap().messages.len(), 2);
        // a second answer can start straight away
        assert!(svc.active.lock().unwrap().is_empty());
    }

    fn chat_with_file(id: &str, file: &str) -> Chat {
        let mut c = chat(ModelRef::local("q"));
        c.id = id.into();
        c.messages = vec![Message {
            id: "1".into(),
            role: Role::User,
            parts: vec![Part::Image {
                file: file.into(),
                mime: "image/png".into(),
            }],
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: String::new(),
            parent_id: None,
            siblings: vec![],
            note: None,
        }];
        c
    }

    #[test]
    fn h1_save_chat_refuses_paths_outside_attachments() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            "/etc/passwd",
            "attachments/c1/../../../secret",
            "../secret",
            "C:\\x",
            "attachments/c1/C:x",
            "attachments/c1/a\\b",
            "attachments/other/x.png",
            "attachments/c1/",
            "attachments//c1/x.png",
        ] {
            let r = save_chat(dir.path(), chat_with_file("c1", bad));
            assert!(
                matches!(r, Err(OnyxError::Invalid(_))),
                "{bad} was accepted"
            );
        }
    }

    #[test]
    fn h1_save_chat_accepts_valid_attachment_and_keeps_stored_files() {
        let dir = tempfile::tempdir().unwrap();
        save_chat(dir.path(), chat_with_file("c1", "attachments/c1/cat.png")).unwrap();
        // A later save that tries to swap the stored file for another path keeps the stored one.
        let mut again = chat_with_file("c1", "/etc/passwd");
        again.messages[0]
            .parts
            .push(Part::Text { text: "hi".into() });
        let saved = save_chat(dir.path(), again).unwrap();
        assert!(matches!(&saved.messages[0].parts[0],
            Part::Image { file, .. } if file == "attachments/c1/cat.png"));
    }

    #[test]
    fn h1_file_part_refuses_files_outside_chats_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("chats")).unwrap();
        std::fs::write(dir.path().join("secret.txt"), b"top secret").unwrap();
        let w = file_part(dir.path(), "../secret.txt", "s", "text/plain", false);
        assert!(matches!(w, WirePart::Text(_)));
        let abs = dir.path().join("secret.txt");
        let w = file_part(dir.path(), abs.to_str().unwrap(), "s", "text/plain", false);
        assert!(matches!(w, WirePart::Text(_)));
    }

    // ---------- P31: branches, instructions, export ----------

    fn emitter() -> ChatEmitter {
        Arc::new(|_| {})
    }

    fn text(t: &str) -> Vec<IncomingPart> {
        vec![IncomingPart::Text { text: t.into() }]
    }

    fn texts(c: &Chat) -> Vec<String> {
        c.messages
            .iter()
            .map(|m| match &m.parts[0] {
                Part::Text { text } => text.clone(),
                _ => String::new(),
            })
            .collect()
    }

    /// Counts every message of a chat on disk, whichever branch it is on.
    fn stored_count(dir: &Path, id: &str) -> usize {
        let c = load_full(dir, id).unwrap();
        c.messages.len() + c.other_messages.len()
    }

    #[test]
    fn p31_old_linear_chat_loads_as_one_branch_and_keeps_working() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("chats")).unwrap();
        // Exactly the shape written before branches existed: no parentId, no otherMessages.
        std::fs::write(
            dir.path().join("chats/old1.json"),
            r#"{"id":"old1","title":"Old","projectId":null,"createdAt":"2026-01-01T00:00:00.000Z","updatedAt":"2026-01-01T00:00:00.000Z",
              "model":{"provider":"local","model":"q"},
              "messages":[
               {"id":"a","role":"user","parts":[{"kind":"text","text":"hi"}],"model":null,"stats":null,"reasoning":null,"createdAt":"2026-01-01T00:00:00.000Z"},
               {"id":"b","role":"assistant","parts":[{"kind":"text","text":"hello"}],"model":null,"stats":null,"reasoning":null,"createdAt":"2026-01-01T00:00:01.000Z"},
               {"id":"c","role":"user","parts":[{"kind":"text","text":"more"}],"model":null,"stats":null,"reasoning":null,"createdAt":"2026-01-01T00:00:02.000Z"}]}"#,
        )
        .unwrap();
        let c = get_chat(dir.path(), "old1").unwrap();
        assert_eq!(texts(&c), ["hi", "hello", "more"]);
        assert!(
            c.messages.iter().all(|m| m.siblings.is_empty()),
            "one branch: no alternatives"
        );
        assert_eq!(c.messages[2].parent_id.as_deref(), Some("b"));
        assert!(c.other_messages.is_empty());
        // Saving it (for example to change the model) keeps everything.
        let saved = save_chat(dir.path(), c).unwrap();
        assert_eq!(saved.messages.len(), 3);
        assert_eq!(stored_count(dir.path(), "old1"), 3);
    }

    #[tokio::test]
    async fn p31_edit_and_regenerate_make_branches_and_no_branch_is_ever_lost() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["Hello ", "there"])))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, _) = service(dir.path(), server.uri());
        let c = save_chat(dir.path(), chat(ModelRef::local("q"))).unwrap();
        svc.send_message(&c.id, text("first"), ChatOptions::default(), emitter())
            .await
            .unwrap();
        svc.send_message(&c.id, text("second"), ChatOptions::default(), emitter())
            .await
            .unwrap();
        let before = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(before.messages.len(), 4);
        let (q1, a1, q2) = (
            before.messages[0].id.clone(),
            before.messages[1].id.clone(),
            before.messages[2].id.clone(),
        );

        // Edit the first question: a new branch starts there; the old one is kept.
        svc.edit_message(
            &c.id,
            &q1,
            "first, reworded",
            ChatOptions::default(),
            emitter(),
        )
        .await
        .unwrap();
        let edited = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(texts(&edited)[0], "first, reworded");
        assert_eq!(
            edited.messages.len(),
            2,
            "the new branch has the edit and its answer"
        );
        assert_eq!(edited.messages[0].siblings.len(), 2);
        assert_eq!(
            edited.messages[0].siblings[0], q1,
            "the original is version 1"
        );
        assert!(
            edited.other_messages.is_empty(),
            "reading a chat does not send other branches"
        );
        assert_eq!(stored_count(dir.path(), &c.id), 6, "nothing lost");
        // The model saw only the new branch.
        let reqs = server.received_requests().await.unwrap();
        let sent: serde_json::Value = serde_json::from_slice(&reqs.last().unwrap().body).unwrap();
        assert_eq!(sent["messages"].as_array().unwrap().len(), 1);
        assert_eq!(sent["messages"][0]["content"], "first, reworded");

        // Go back to the original branch: all four messages are back, including what followed.
        let back = select_branch(dir.path(), &c.id, &q1).unwrap();
        assert_eq!(texts(&back)[..3], ["first", "Hello there", "second"]);
        assert_eq!(back.messages.len(), 4);
        assert_eq!(stored_count(dir.path(), &c.id), 6);

        // Regenerate the first answer: a second version at that spot; the old one keeps its follow-up.
        svc.regenerate(&c.id, &a1, ChatOptions::default(), emitter())
            .await
            .unwrap();
        let regen = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(regen.messages.len(), 2);
        assert_eq!(regen.messages[1].siblings.len(), 2);
        assert_eq!(regen.messages[1].siblings[0], a1);
        assert_eq!(stored_count(dir.path(), &c.id), 7);
        let old = select_branch(dir.path(), &c.id, &a1).unwrap();
        assert!(
            old.messages.iter().any(|m| m.id == q2),
            "the follow-up question is still there"
        );
        assert_eq!(old.messages.len(), 4);

        // Saving the chat as a screen holds it (only the shown branch, e.g. a model change) loses nothing.
        let mut shown = get_chat(dir.path(), &c.id).unwrap();
        shown.model = ModelRef::local("other");
        save_chat(dir.path(), shown).unwrap();
        assert_eq!(stored_count(dir.path(), &c.id), 7);
        let mut stale = regen.clone();
        stale.title = "Renamed".into();
        save_chat(dir.path(), stale).unwrap();
        assert_eq!(
            stored_count(dir.path(), &c.id),
            7,
            "even a stale copy cannot drop a branch"
        );
    }

    #[test]
    fn a_stale_shorter_copy_from_the_screen_keeps_the_stored_shown_branch() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = save_chat(dir.path(), chat(ModelRef::local("q"))).unwrap();
        let mk = |id: &str, role: Role, parent: Option<&str>| Message {
            id: id.into(),
            role,
            parts: vec![Part::Text { text: id.into() }],
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: now(),
            parent_id: parent.map(String::from),
            siblings: Vec::new(),
            note: None,
        };
        c.messages = vec![
            mk("q1", Role::User, None),
            mk("a1", Role::Assistant, Some("q1")),
        ];
        let c = save_chat(dir.path(), c).unwrap();
        // The screen still holds the chat as it was before the next question and answer arrived.
        let stale = c.clone();
        let mut longer = c.clone();
        longer.messages.push(mk("q2", Role::User, Some("a1")));
        longer.messages.push(mk("a2", Role::Assistant, Some("q2")));
        let longer = save_chat_exact(dir.path(), longer).unwrap();
        assert_eq!(longer.messages.len(), 4);
        // The person changed the model on that old copy: details update, the branch does not shrink.
        let mut old = stale.clone();
        old.model = ModelRef::local("other");
        old.title = "Renamed".into();
        let saved = save_chat(dir.path(), old).unwrap();
        assert_eq!(saved.messages.len(), 4, "newer messages stay shown");
        assert_eq!(saved.model, ModelRef::local("other"));
        assert_eq!(saved.title, "Renamed");
        let again = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(again.messages.len(), 4);
        assert_eq!(again.messages[3].id, "a2");
        // A copy that is not a prefix (another branch) is still taken as given.
        let mut other = again.clone();
        other.messages.truncate(2);
        other.messages.push(mk("q3", Role::User, Some("a1")));
        let saved = save_chat(dir.path(), other).unwrap();
        assert_eq!(saved.messages.last().unwrap().id, "q3");
    }

    #[tokio::test]
    async fn p31_only_your_messages_can_be_edited_and_only_answers_regenerated() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["ok"])))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, _) = service(dir.path(), server.uri());
        let c = save_chat(dir.path(), chat(ModelRef::local("q"))).unwrap();
        svc.send_message(&c.id, text("q"), ChatOptions::default(), emitter())
            .await
            .unwrap();
        let got = get_chat(dir.path(), &c.id).unwrap();
        let (q, a) = (got.messages[0].id.clone(), got.messages[1].id.clone());
        assert!(svc
            .edit_message(&c.id, &a, "x", ChatOptions::default(), emitter())
            .await
            .is_err());
        assert!(svc
            .regenerate(&c.id, &q, ChatOptions::default(), emitter())
            .await
            .is_err());
        assert!(svc
            .edit_message(&c.id, &q, "  ", ChatOptions::default(), emitter())
            .await
            .is_err());
        assert_eq!(get_chat(dir.path(), &c.id).unwrap().messages.len(), 2);
        assert!(
            svc.active.lock().unwrap().is_empty(),
            "a refused edit does not leave the chat busy"
        );
    }

    #[tokio::test]
    async fn p31_a_failed_regenerate_shows_the_earlier_answer_again() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["fine"])))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, _) = service(dir.path(), server.uri());
        let c = save_chat(dir.path(), chat(ModelRef::local("q"))).unwrap();
        svc.send_message(&c.id, text("q"), ChatOptions::default(), emitter())
            .await
            .unwrap();
        let a = get_chat(dir.path(), &c.id).unwrap().messages[1].id.clone();
        assert!(svc
            .regenerate(&c.id, &a, ChatOptions::default(), emitter())
            .await
            .is_err());
        let after = get_chat(dir.path(), &c.id).unwrap();
        assert_eq!(after.messages.len(), 2);
        assert_eq!(
            after.messages[1].id, a,
            "the answer you had is back on screen"
        );
    }

    #[test]
    fn p31_a_chosen_instruction_is_added_after_the_projects() {
        let dir = tempfile::tempdir().unwrap();
        let p = Project {
            id: "p".into(),
            name: "P".into(),
            instructions: "Be formal".into(),
            files: vec![],
            default_model: None,
            created_at: String::new(),
        };
        let mut c = chat(ModelRef::local("q"));
        c.messages = vec![Message {
            id: "1".into(),
            role: Role::User,
            parts: vec![Part::Text { text: "hi".into() }],
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: String::new(),
            parent_id: None,
            siblings: vec![],
            note: None,
        }];
        let wire = build_wire_with(dir.path(), &c, Some(&p), Some("Answer in French"), true);
        assert_eq!(wire[0], WireMessage::text(WireRole::System, "Be formal"));
        assert_eq!(
            wire[1],
            WireMessage::text(WireRole::System, "Answer in French")
        );
        assert_eq!(wire.len(), 3);
        let plain = build_wire_with(dir.path(), &c, None, Some("  "), true);
        assert_eq!(plain.len(), 1, "a blank instruction adds nothing");
    }

    #[tokio::test]
    async fn p31_a_chat_remembers_its_instruction_and_it_reaches_the_model() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["ok"])))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, _) = service(dir.path(), server.uri());
        let ins = crate::instructions::save(
            dir.path(),
            crate::instructions::Instruction {
                id: String::new(),
                name: "French".into(),
                text: "Answer in French".into(),
                default_model: None,
                thinking: None,
                created_at: String::new(),
            },
        )
        .unwrap();
        let mut c = chat(ModelRef::local("q"));
        c.instruction_id = Some(ins.id.clone());
        let c = save_chat(dir.path(), c).unwrap();
        svc.send_message(&c.id, text("hello"), ChatOptions::default(), emitter())
            .await
            .unwrap();
        let reqs = server.received_requests().await.unwrap();
        let sent: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!(sent["messages"][0]["role"], "system");
        assert_eq!(sent["messages"][0]["content"], "Answer in French");
        assert_eq!(
            get_chat(dir.path(), &c.id).unwrap().instruction_id,
            Some(ins.id.clone())
        );
        // Deleting the instruction later just means the chat has none.
        crate::instructions::delete(dir.path(), &ins.id).unwrap();
        svc.send_message(&c.id, text("again"), ChatOptions::default(), emitter())
            .await
            .unwrap();
        let reqs = server.received_requests().await.unwrap();
        let sent: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert_eq!(sent["messages"][0]["role"], "user");
    }

    #[test]
    fn p31_export_lists_files_by_name_and_embeds_pictures_only_in_the_print_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = chat(ModelRef::local("q"));
        c.id = "c1".into();
        c.title = "Cats <& dogs>".into();
        std::fs::create_dir_all(dir.path().join("chats/attachments/c1")).unwrap();
        std::fs::write(dir.path().join("chats/attachments/c1/cat.png"), b"PNGDATA").unwrap();
        let mk = |id: &str, role: Role, parts: Vec<Part>| Message {
            id: id.into(),
            role,
            parts,
            model: (role == Role::Assistant).then_some(ModelRef::local("qwen")),
            stats: None,
            reasoning: Some("secret thoughts".into()),
            reasoning_ms: None,
            created_at: String::new(),
            parent_id: None,
            siblings: vec![],
            note: None,
        };
        c.messages = vec![
            mk(
                "1",
                Role::User,
                vec![
                    Part::Text {
                        text: "Look <b>here</b>".into(),
                    },
                    Part::Image {
                        file: "attachments/c1/cat.png".into(),
                        mime: "image/png".into(),
                    },
                    Part::Document {
                        file: "attachments/c1/notes.txt".into(),
                        name: "notes.txt".into(),
                        mime: "text/plain".into(),
                    },
                ],
            ),
            mk(
                "2",
                Role::Assistant,
                vec![Part::Text {
                    text: "A cat:\n```rust\nlet x = 1 < 2;\n```".into(),
                }],
            ),
        ];
        let c = save_chat(dir.path(), c).unwrap();
        let md = export_chat(dir.path(), &c.id, ExportFormat::Markdown).unwrap();
        assert_eq!(md.file_name, "Cats _& dogs_.md");
        assert!(md.content.starts_with("# Cats <& dogs>"));
        assert!(md.content.contains("## You") && md.content.contains("## Assistant (qwen)"));
        assert!(
            md.content.contains("[Picture: cat.png]") && md.content.contains("[File: notes.txt]")
        );
        assert!(!md.content.contains("base64") && !md.content.contains("secret thoughts"));
        let html = export_chat(dir.path(), &c.id, ExportFormat::Html).unwrap();
        assert!(html.content.contains("data:image/png;base64,"));
        assert!(
            html.content.contains("Look &lt;b&gt;here&lt;/b&gt;"),
            "text is escaped"
        );
        assert!(html.content.contains("<pre>") && html.content.contains("1 &lt; 2"));
        assert!(!html.content.contains("secret thoughts"));
        assert!(html.content.contains("[File: notes.txt]"));
    }

    // ---------- P36: exact answer format ----------

    #[tokio::test]
    async fn p36_the_chosen_format_is_sent_and_a_refusing_server_is_explained() {
        let server = MockServer::start().await;
        Mock::given(method("POST")).and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["{}"]))).mount(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, _) = service(dir.path(), server.uri());
        crate::answer_format::save(dir.path(), crate::answer_format::AnswerFormat {
            mode: crate::answer_format::FormatMode::Schema,
            schema: r#"{"type":"object","properties":{"a":{"type":"integer"}}}"#.into(),
        }).unwrap();
        let c = save_chat(dir.path(), chat(ModelRef::local("m"))).unwrap();
        let emit: ChatEmitter = Arc::new(|_| {});
        svc.send_message(&c.id, text("give json"), ChatOptions::default(), emit.clone()).await.unwrap();
        let reqs = server.received_requests().await.unwrap();
        let req: serde_json::Value = serde_json::from_slice(&reqs.iter().find(|r| r.method.as_str() == "POST").unwrap().body).unwrap();
        assert_eq!(req["response_format"]["type"], "json_schema");
        assert_eq!(req["response_format"]["json_schema"]["schema"]["type"], "object");

        let bad = MockServer::start().await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({"error":{"message":"unknown field"}}))).mount(&bad).await;
        let dir2 = tempfile::tempdir().unwrap();
        let (svc2, _) = service(dir2.path(), bad.uri());
        crate::answer_format::save(dir2.path(), crate::answer_format::AnswerFormat { mode: crate::answer_format::FormatMode::Json, schema: String::new() }).unwrap();
        let c2 = save_chat(dir2.path(), chat(ModelRef::local("m"))).unwrap();
        let err = svc2.send_message(&c2.id, text("x"), ChatOptions::default(), emit).await.unwrap_err();
        assert!(err.message().contains("refused the exact answer format"), "{}", err.message());
    }

    // ---------- P36: compare ----------

    async fn compare_rig() -> (tempfile::TempDir, ChatService, MockServer, MockServer, String) {
        let local = MockServer::start().await;
        Mock::given(method("POST")).and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["local ", "answer"]))).mount(&local).await;
        let cloud = MockServer::start().await;
        Mock::given(method("POST")).and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse(&["cloud answer"]))).mount(&cloud).await;
        Mock::given(method("GET")).and(path("/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"data":[{"id":"gpt-4o"}]}))).mount(&cloud).await;
        let dir = tempfile::tempdir().unwrap();
        let (svc, _) = service(dir.path(), local.uri());
        svc.providers.connect_provider(crate::providers::ProviderKind::Openai, "", Some(&cloud.uri()), "k").await.unwrap();
        let c = save_chat(dir.path(), chat(ModelRef::local("m"))).unwrap();
        (dir, svc, local, cloud, c.id)
    }

    #[tokio::test]
    async fn p36_compare_keeps_both_answers_as_branches_and_keep_this_one_switches() {
        let (dir, svc, _l, _c, id) = compare_rig().await;
        let events = Arc::new(Mutex::new(Vec::<ChatEvent>::new()));
        let ev = events.clone();
        let emit: ChatEmitter = Arc::new(move |e| ev.lock().unwrap().push(e));
        let other = ModelRef { provider: "openai".into(), model: "gpt-4o".into() };
        let out = svc.compare_message(&id, text("which is better?"), other.clone(), ChatOptions::default(), emit).await.unwrap();
        assert_eq!(out.answers.len(), 2);
        let (a, b) = (out.answers[0].message.clone().unwrap(), out.answers[1].message.clone().unwrap());
        assert_eq!(a.parent_id, b.parent_id, "two answers to the same message");
        assert_eq!(b.model.as_ref().unwrap(), &other);
        assert!(a.stats.is_some() && b.stats.is_some(), "speed is kept for each");
        let evs = events.lock().unwrap();
        for side in [0u8, 1] {
            assert!(evs.iter().any(|e| e.side == Some(side) && e.done), "side {side} finished");
        }
        drop(evs);
        let saved = get_chat(dir.path(), &id).unwrap();
        assert_eq!(saved.messages.last().unwrap().id, a.id);
        assert!(load_full(dir.path(), &id).unwrap().other_messages.iter().any(|m| m.id == b.id));
        assert_eq!(saved.messages.last().unwrap().siblings.len(), 2);
        let kept = select_branch(dir.path(), &id, &b.id).unwrap();
        assert_eq!(kept.messages.last().unwrap().id, b.id);
        assert!(load_full(dir.path(), &id).unwrap().other_messages.iter().any(|m| m.id == a.id));
        assert_eq!(kept.messages.iter().filter(|m| m.role == Role::User).count(), 1);
    }

    #[tokio::test]
    async fn p36_two_local_models_are_compared_only_when_both_are_ready_on_separate_cards() {
        let (dir, svc, local, _c, id) = compare_rig().await;
        let emit: ChatEmitter = Arc::new(|_| {});
        // Nothing keeps two models ready: refused, and nothing is saved or asked of the AI.
        let err = svc.compare_message(&id, text("hi"), ModelRef::local("other"), ChatOptions::default(), emit.clone()).await.unwrap_err();
        assert!(err.to_string().contains("needs both ready on separate graphics cards"), "{err}");
        assert!(local.received_requests().await.unwrap().iter().all(|r| r.method.as_str() != "POST"));
        assert!(get_chat(dir.path(), &id).unwrap().messages.iter().all(|m| m.role != Role::User));
        // The planner's saved plan keeps both ready, each on its own card: they answer at once.
        let plan = |gpus: [usize; 2]| crate::router::RouterPlan {
            fits_together: true,
            ready: ["m", "other"]
                .iter()
                .zip(gpus)
                .map(|(n, g)| crate::router::RouterMember { id: n.to_string(), name: n.to_string(), alias: n.to_string(), gpu: g })
                .collect(),
            sleeping: vec![],
            max_loaded: 2,
            park_mib: 0,
            message: String::new(),
        };
        let save = |p| {
            crate::router::save_router(
                dir.path(),
                &crate::router::RouterSettings { enabled: true, models: vec!["m".into(), "other".into()], plan: Some(p) },
            )
            .unwrap()
        };
        save(plan([0, 0]));
        assert!(svc.compare_message(&id, text("hi"), ModelRef::local("other"), ChatOptions::default(), emit.clone()).await.is_err(), "same card is not separate");
        save(plan([0, 1]));
        let out = svc.compare_message(&id, text("hi"), ModelRef::local("other"), ChatOptions::default(), emit.clone()).await.unwrap();
        assert!(!out.sequential && out.note.is_none());
        assert_eq!(out.answers.iter().filter(|a| a.message.is_some()).count(), 2);
        assert!(svc.compare_message(&id, text("hi"), ModelRef::local("m"), ChatOptions::default(), emit).await.is_err());
    }

    #[tokio::test]
    async fn p36_moving_to_another_branch_while_comparing_keeps_both_answers_with_their_question() {
        let (dir, svc, _l, _c, id) = compare_rig().await;
        // A chat showing U1 → A1, with another answer A1b to U1 on a second branch.
        let mut c = load_full(dir.path(), &id).unwrap();
        let msg = |role, text: &str, parent: Option<&str>| Message {
            id: new_id(),
            role,
            parts: vec![Part::Text { text: text.into() }],
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: now(),
            parent_id: parent.map(String::from),
            siblings: Vec::new(),
            note: None,
        };
        let u1 = msg(Role::User, "hello", None);
        let a1 = msg(Role::Assistant, "first answer", Some(&u1.id));
        let a1b = msg(Role::Assistant, "other answer", Some(&u1.id));
        let (u1_id, a1b_id) = (u1.id.clone(), a1b.id.clone());
        c.messages = vec![u1, a1];
        c.other_messages = vec![a1b];
        save_chat(dir.path(), c).unwrap();
        // While the answers are being written, another device (or a search hit) shows the other branch.
        let (d, chat, b) = (dir.path().to_path_buf(), id.clone(), a1b_id.clone());
        let moved = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let m2 = moved.clone();
        let emit: ChatEmitter = Arc::new(move |e: ChatEvent| {
            if e.side.is_some() && !m2.swap(true, std::sync::atomic::Ordering::SeqCst) {
                select_branch(&d, &chat, &b).unwrap();
            }
        });
        let other = ModelRef { provider: "openai".into(), model: "gpt-4o".into() };
        let out = svc.compare_message(&id, text("and now?"), other, ChatOptions::default(), emit).await.unwrap();
        assert!(moved.load(std::sync::atomic::Ordering::SeqCst));
        let shown: Vec<_> = get_chat(dir.path(), &id).unwrap().messages.iter().map(|m| m.id.clone()).collect();
        assert_eq!(shown, [u1_id, a1b_id], "the branch the person moved to is left as it was");
        // Both answers are kept, each linked to the question they answer, and that branch can be shown again.
        let full = load_full(dir.path(), &id).unwrap();
        for a in &out.answers {
            let m = a.message.as_ref().unwrap();
            let kept = find_message(&full, &m.id).expect("answer kept");
            assert_eq!(kept.parent_id.as_deref(), Some(out.user_message_id.as_str()));
        }
        let back = select_branch(dir.path(), &id, out.answers[1].message.as_ref().unwrap().id.as_str()).unwrap();
        let roles: Vec<_> = back.messages.iter().map(|m| m.role).collect();
        assert_eq!(roles, [Role::User, Role::Assistant, Role::User, Role::Assistant]);
        assert_eq!(back.messages[2].id, out.user_message_id);
    }

    #[tokio::test]
    async fn p36_one_side_failing_still_keeps_the_other_answer() {
        let (dir, svc, _l, cloud, id) = compare_rig().await;
        cloud.reset().await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(429)).mount(&cloud).await;
        let emit: ChatEmitter = Arc::new(|_| {});
        let other = ModelRef { provider: "openai".into(), model: "gpt-4o".into() };
        let out = svc.compare_message(&id, text("hi"), other, ChatOptions::default(), emit).await.unwrap();
        assert!(out.answers[0].message.is_some());
        assert!(out.answers[1].message.is_none() && out.answers[1].error.as_ref().unwrap().message.contains("too many requests"));
        assert_eq!(get_chat(dir.path(), &id).unwrap().messages.last().unwrap().role, Role::Assistant);
    }
}

#[cfg(test)]
mod tool_loop_tests {
    use super::*;
    use crate::chat_stream::{DeltaFn, StreamOutcome};
    use crate::providers::CloudModel;
    use crate::secrets::MemoryStore;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type Step = Box<dyn Fn(&ChatOptions, &[WireMessage]) -> (String, Vec<ToolCall>) + Send + Sync>;

    /// A provider that answers from a script and remembers what it was asked.
    struct Fake {
        step: Step,
        asked: Mutex<Vec<(usize, Vec<WireMessage>)>>,
    }

    #[async_trait::async_trait]
    impl Provider for Fake {
        async fn list_models(&self, _k: &str) -> Result<Vec<CloudModel>> {
            Ok(vec![])
        }
        async fn stream_chat(
            &self,
            _k: &str,
            _m: &str,
            messages: &[WireMessage],
            options: &ChatOptions,
            cb: DeltaFn<'_>,
            _c: &CancellationToken,
        ) -> Result<StreamOutcome> {
            self.asked
                .lock()
                .unwrap()
                .push((options.tools.len(), messages.to_vec()));
            let (text, tool_calls) = (self.step)(options, messages);
            if !text.is_empty() {
                cb(Delta {
                    text,
                    reasoning: String::new(),
                });
            }
            Ok(StreamOutcome {
                tokens: Some(1),
                tool_calls,
            })
        }
    }

    struct Counting {
        n: AtomicUsize,
        sleep: Option<std::time::Duration>,
    }

    #[async_trait::async_trait]
    impl ToolRunner for Counting {
        async fn run(
            &self,
            _c: &ToolCall,
            _s: &ToolSettings,
        ) -> std::result::Result<ToolOutput, String> {
            self.n.fetch_add(1, Ordering::SeqCst);
            if let Some(d) = self.sleep {
                tokio::time::sleep(d).await;
            }
            Ok(ToolOutput {
                text: "ok".into(),
                attachment: None,
                extra: Vec::new(),
            })
        }
    }

    fn calc(i: usize) -> ToolCall {
        ToolCall {
            id: format!("c{i}"),
            name: "calculator".into(),
            arguments: r#"{"expression":"1+1"}"#.into(),
            thought_signature: None,
        }
    }

    fn settings() -> ToolSettings {
        ToolSettings {
            calculator: true,
            current_time: true,
            ..Default::default()
        }
    }

    struct Rig {
        dir: tempfile::TempDir,
        svc: Arc<ChatService>,
        runner: Arc<Counting>,
        chat_id: String,
        events: Arc<Mutex<Vec<ChatEvent>>>,
        /// What each call reads as "are the tools on in Settings".
        tools_on: Arc<std::sync::atomic::AtomicBool>,
    }

    fn rig(sleep: Option<std::time::Duration>) -> Rig {
        rig_with(sleep, settings)
    }

    /// A rig whose saved Settings > Tools are `on` (while the tools are on).
    fn rig_with(sleep: Option<std::time::Duration>, on: fn() -> ToolSettings) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(MemoryStore::default());
        let providers = Arc::new(ProviderService::new(dir.path(), store.clone()));
        let runner = Arc::new(Counting {
            n: AtomicUsize::new(0),
            sleep,
        });
        let tools_on = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let flag = tools_on.clone();
        let svc = Arc::new(
            ChatService::new(
                dir.path(),
                providers,
                store,
                Arc::new(|| "http://127.0.0.1:1".to_string()),
            )
            .with_tool_runner(runner.clone())
            .with_settings_source(move |_| {
                if flag.load(Ordering::SeqCst) {
                    on()
                } else {
                    ToolSettings::default()
                }
            }),
        );
        let mut c = Chat {
            id: String::new(),
            title: "t".into(),
            project_id: None,
            created_at: String::new(),
            updated_at: String::new(),
            model: ModelRef::local("m"),
            messages: vec![],
            other_messages: vec![],
            instruction_id: None,
            reply_error: None,
        };
        c.messages.push(Message {
            id: new_id(),
            role: Role::User,
            parts: vec![Part::Text {
                text: "what is 1+1?".into(),
            }],
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: now(),
            parent_id: None,
            siblings: Vec::new(),
            note: None,
        });
        let saved = save_chat(dir.path(), c).unwrap();
        Rig {
            dir,
            svc,
            runner,
            chat_id: saved.id,
            events: Arc::new(Mutex::new(Vec::new())),
            tools_on,
        }
    }

    impl Rig {
        /// An emitter that records events and answers every card with `answer` (when given).
        fn emitter(&self, answer: Option<Decision>) -> ChatEmitter {
            let svc = self.svc.clone();
            let events = self.events.clone();
            Arc::new(move |e: ChatEvent| {
                if let (Some(t), Some(d)) = (&e.tool, answer) {
                    if t.status == ToolStatus::Asking {
                        svc.answer_tool_call(&e.chat_id, &t.call_id, d).unwrap();
                    }
                }
                events.lock().unwrap().push(e);
            })
        }

        async fn run(
            &self,
            p: &Fake,
            answer: Option<Decision>,
            token: CancellationToken,
        ) -> Result<Message> {
            self.svc
                .reply_loop(
                    p,
                    "",
                    "m",
                    &ModelRef::local("m"),
                    &self.chat_id,
                    ChatOptions {
                        use_tools: true,
                        ..Default::default()
                    },
                    settings(),
                    self.emitter(answer),
                    token,
                )
                .await
        }

        fn saved(&self) -> Chat {
            get_chat(self.dir.path(), &self.chat_id).unwrap()
        }
    }

    fn once_then_text(calls: Vec<ToolCall>) -> Fake {
        let queue = Mutex::new(VecDeque::from([calls]));
        Fake {
            step: Box::new(move |_o, _m| match queue.lock().unwrap().pop_front() {
                Some(c) => (String::new(), c),
                None => ("The answer is 2.".into(), vec![]),
            }),
            asked: Mutex::new(vec![]),
        }
    }

    #[tokio::test]
    async fn an_exact_answer_format_with_tools_on_is_not_silently_dropped() {
        let json_format = || crate::answer_format::AnswerFormat { mode: crate::answer_format::FormatMode::Json, schema: String::new() };
        let fake = || Fake { step: Box::new(|_o, _m| ("{}".into(), vec![])), asked: Mutex::new(vec![]) };
        let rig1 = rig(None);
        crate::answer_format::save(rig1.dir.path(), json_format()).unwrap();
        let p = fake();
        let m = rig1.run(&p, None, CancellationToken::new()).await.unwrap();
        assert_eq!(m.note.as_deref(), Some("Exact answer format is off while tools are on."));
        assert_eq!(rig1.saved().messages.last().unwrap().note.as_deref(), Some(FORMAT_OFF_WITH_TOOLS));
        assert!(p.asked.lock().unwrap().iter().all(|(tools, _)| *tools > 0), "tools were offered");
        // No note without a format.
        let rig2 = rig(None);
        assert!(rig2.run(&fake(), None, CancellationToken::new()).await.unwrap().note.is_none());
        // And none when no tool is offered: the format is sent as chosen.
        let rig3 = rig(None);
        crate::answer_format::save(rig3.dir.path(), json_format()).unwrap();
        let m = rig3
            .svc
            .reply_loop(&fake(), "", "m", &ModelRef::local("m"), &rig3.chat_id, ChatOptions::default(), ToolSettings::default(), rig3.emitter(None), CancellationToken::new())
            .await
            .unwrap();
        assert!(m.note.is_none());
    }

    #[tokio::test]
    async fn no_tool_runs_until_the_person_approves_it() {
        let rig = Rig { ..rig(None) };
        let p = Arc::new(once_then_text(vec![calc(1)]));
        let task = {
            let (svc, id, events) = (rig.svc.clone(), rig.chat_id.clone(), rig.events.clone());
            let p = p.clone();
            let emit = rig.emitter(None);
            tokio::spawn(async move {
                let _ = (&svc, &events);
                svc.reply_loop(
                    p.as_ref(),
                    "",
                    "m",
                    &ModelRef::local("m"),
                    &id,
                    ChatOptions {
                        use_tools: true,
                        ..Default::default()
                    },
                    settings(),
                    emit,
                    CancellationToken::new(),
                )
                .await
            })
        };
        // Wait for the card.
        let call_id = loop {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            let found = rig.events.lock().unwrap().iter().find_map(|e| {
                e.tool
                    .as_ref()
                    .filter(|t| t.status == ToolStatus::Asking)
                    .map(|t| t.call_id.clone())
            });
            if let Some(id) = found {
                break id;
            }
        };
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), 0, "nothing ran before the answer");
        let card = rig.events.lock().unwrap().iter().find_map(|e| e.tool.clone()).unwrap();
        assert_eq!(card.summary, "Work out 1+1");
        rig.svc
            .answer_tool_call(&rig.chat_id, &call_id, Decision::Once)
            .unwrap();
        let msg = task.await.unwrap().unwrap();
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), 1);
        assert_eq!(msg.role, Role::Assistant);
        // History: user, assistant (call), tool (result), assistant (answer).
        let roles: Vec<_> = rig.saved().messages.iter().map(|m| m.role).collect();
        assert_eq!(roles, [Role::User, Role::Assistant, Role::Tool, Role::Assistant]);
        // A card can only be answered once.
        assert!(rig.svc.answer_tool_call(&rig.chat_id, &call_id, Decision::Once).is_err());
    }

    fn py(i: usize) -> ToolCall {
        ToolCall {
            id: format!("p{i}"),
            name: "run_python".into(),
            arguments: r#"{"code":"print(6*7)"}"#.into(),
            thought_signature: None,
        }
    }

    fn python_on() -> ToolSettings {
        ToolSettings { run_python: true, ..Default::default() }
    }

    /// The secret a screen makes for one Python card (64 hex digits in the app).
    fn screen_secret(call_id: &str) -> String {
        format!("{:0>64}", call_id.bytes().map(|b| format!("{b:02x}")).collect::<String>())
    }

    /// One reply whose model asks for three `run_python` calls (one id repeated). Every card first gets "Always
    /// allow" (refused in core) and "Allow once" without a screen to run it (refused, the card stays open), then
    /// "Allow once" from a screen; only that screen's secret can send the result back.
    #[tokio::test]
    async fn python_is_asked_about_every_time_and_runs_only_on_the_screen_that_allowed_it() {
        let rig = rig_with(None, python_on);
        let asked = Arc::new(Mutex::new(Vec::new()));
        {
            let host = rig.svc.sandbox().clone();
            let seen = asked.clone();
            let h2 = host.clone();
            host.set_asker(Arc::new(move |req| {
                seen.lock().unwrap().push((req.code.clone(), req.runner.clone()));
                // Another screen (it saw the request, not the secret) can't answer for it.
                assert!(h2.complete(&req.chat_id, &req.call_id, &screen_secret("other"), crate::sandbox::SandboxResult::default()).is_err());
                h2.complete(&req.chat_id, &req.call_id, &screen_secret(&req.call_id), crate::sandbox::SandboxResult { stdout: "42\n".into(), ..Default::default() }).unwrap();
            }));
        }
        let refused = Arc::new(AtomicUsize::new(0));
        let svc = rig.svc.clone();
        let events = rig.events.clone();
        let r2 = refused.clone();
        let emit: ChatEmitter = Arc::new(move |e: ChatEvent| {
            if let Some(t) = &e.tool {
                if t.status == ToolStatus::Asking {
                    if svc.answer_tool_call(&e.chat_id, &t.call_id, Decision::Always).is_err() {
                        r2.fetch_add(1, Ordering::SeqCst);
                    }
                    if svc.answer_tool_call(&e.chat_id, &t.call_id, Decision::Once).is_err() {
                        r2.fetch_add(1, Ordering::SeqCst);
                    }
                    svc.answer_tool_call_from(&e.chat_id, &t.call_id, Decision::Once, Some(&screen_secret(&t.call_id))).unwrap();
                }
            }
            events.lock().unwrap().push(e);
        });
        let p = once_then_text(vec![py(1), py(2), py(1)]);
        rig.svc
            .reply_loop(&p, "", "m", &ModelRef::local("m"), &rig.chat_id, ChatOptions { use_tools: true, ..Default::default() }, python_on(), emit, CancellationToken::new())
            .await
            .unwrap();
        // Every call got its own card (a repeated id is renamed first), each asked about even after "Always".
        let cards: Vec<String> = rig.events.lock().unwrap().iter().filter_map(|e| e.tool.as_ref().filter(|t| t.status == ToolStatus::Asking).map(|t| t.call_id.clone())).collect();
        assert_eq!(cards.len(), 3);
        assert_eq!(refused.load(Ordering::SeqCst), 6);
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 3);
        for ((code, runner), card) in asked.iter().zip(&cards) {
            assert_eq!(code, "print(6*7)");
            assert_eq!(runner, &crate::sandbox::runner_id(&screen_secret(card)), "the screen that allowed this card runs it");
        }
        let saved = rig.saved();
        let statuses: Vec<_> = saved.messages.iter().flat_map(|m| m.parts.iter()).filter_map(|p| match p {
            Part::ToolResult { status, .. } => Some(status.clone()),
            _ => None,
        }).collect();
        assert_eq!(statuses, ["done", "done", "done"]);
    }

    #[tokio::test]
    async fn declining_tells_the_model_the_person_declined_and_runs_nothing() {
        let rig = rig(None);
        let p = once_then_text(vec![calc(1)]);
        let msg = rig.run(&p, Some(Decision::Deny), CancellationToken::new()).await.unwrap();
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), 0);
        assert_eq!(msg.parts, vec![Part::Text { text: "The answer is 2.".into() }]);
        let second = &p.asked.lock().unwrap()[1].1;
        let result = second
            .iter()
            .flat_map(|m| m.parts.iter())
            .find_map(|p| match p {
                WirePart::ToolResult { content, .. } => Some(content.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(result, "The person declined.");
        let saved = rig.saved();
        match &saved.messages[2].parts[0] {
            Part::ToolResult { status, content, .. } => {
                assert_eq!(status, "declined");
                assert_eq!(content, tools::DECLINED);
            }
            other => panic!("{other:?}"),
        }
        let statuses: Vec<_> = rig
            .events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| e.tool.as_ref().map(|t| t.status))
            .collect();
        assert_eq!(statuses, [ToolStatus::Asking, ToolStatus::Declined]);
    }

    #[tokio::test]
    async fn a_reply_may_use_at_most_eight_tool_calls() {
        let rig = rig(None);
        // Always asks for a tool while it is offered one.
        let p = Fake {
            step: Box::new(|o, _m| {
                if o.tools.is_empty() {
                    ("Here is what I found.".into(), vec![])
                } else {
                    (String::new(), vec![calc(0)])
                }
            }),
            asked: Mutex::new(vec![]),
        };
        let msg = rig.run(&p, Some(Decision::Always), CancellationToken::new()).await.unwrap();
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), tools::MAX_TOOL_CALLS);
        assert_eq!(tools::MAX_TOOL_CALLS, 8);
        let asked = p.asked.lock().unwrap();
        assert_eq!(asked.len(), 9, "eight rounds with tools, then a last one without");
        assert!(asked[..8].iter().all(|(n, _)| *n > 0));
        assert_eq!(asked[8].0, 0, "after the cap the model is offered no tools");
        assert_eq!(msg.parts, vec![Part::Text { text: "Here is what I found.".into() }]);
    }

    #[tokio::test]
    async fn twenty_calls_in_one_round_keep_and_run_only_eight() {
        let rig = rig(None);
        let p = once_then_text((0..20).map(calc).collect());
        rig.run(&p, Some(Decision::Always), CancellationToken::new()).await.unwrap();
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), 8);
        let saved = rig.saved();
        let stored_calls = saved.messages[1]
            .parts
            .iter()
            .filter(|p| matches!(p, Part::ToolCall { .. }))
            .count();
        assert_eq!(stored_calls, 8, "extra calls aren't stored");
        let results: Vec<_> = saved.messages[2]
            .parts
            .iter()
            .filter_map(|p| match p {
                Part::ToolResult { status, .. } => Some(status.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(results.len(), 8, "every stored call has its answer so the history stays valid");
        assert!(results.iter().all(|s| s == "done"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_card_nobody_answers_expires_after_five_minutes_as_not_allowed() {
        assert_eq!(tools::APPROVAL_TIMEOUT, std::time::Duration::from_secs(300));
        let rig = rig(None);
        let p = once_then_text(vec![calc(1)]);
        rig.run(&p, None, CancellationToken::new()).await.unwrap();
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), 0, "nothing ran");
        match &rig.saved().messages[2].parts[0] {
            Part::ToolResult { status, content, .. } => {
                assert_eq!(status, "declined");
                assert_eq!(content, "The person didn't answer in time.");
            }
            other => panic!("{other:?}"),
        }
        assert!(rig.svc.pending_tool_calls(&rig.chat_id).is_empty(), "the expired card is gone");
        // An explicit No keeps its own words.
        let rig = rig_again();
        let p = once_then_text(vec![calc(1)]);
        rig.run(&p, Some(Decision::Deny), CancellationToken::new()).await.unwrap();
        match &rig.saved().messages[2].parts[0] {
            Part::ToolResult { content, .. } => assert_eq!(content, "The person declined."),
            other => panic!("{other:?}"),
        }
    }

    fn rig_again() -> Rig {
        rig(None)
    }

    #[tokio::test]
    async fn a_waiting_card_can_be_found_by_a_screen_that_loads_the_chat() {
        let rig = rig(None);
        let p = Arc::new(once_then_text(vec![calc(1)]));
        let task = {
            let (svc, id, p, emit) = (rig.svc.clone(), rig.chat_id.clone(), p.clone(), rig.emitter(None));
            tokio::spawn(async move {
                svc.reply_loop(p.as_ref(), "", "m", &ModelRef::local("m"), &id, ChatOptions { use_tools: true, ..Default::default() }, settings(), emit, CancellationToken::new())
                    .await
            })
        };
        let card = loop {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            if let Some(c) = rig.svc.pending_tool_calls(&rig.chat_id).into_iter().next() {
                break c;
            }
        };
        assert_eq!(card.status, ToolStatus::Asking);
        assert_eq!(card.name, "calculator");
        assert!(card.summary.starts_with("Work out"));
        assert!(rig.svc.pending_tool_calls("another-chat").is_empty());
        rig.svc.answer_tool_call(&rig.chat_id, &card.call_id, Decision::Once).unwrap();
        task.await.unwrap().unwrap();
        assert!(rig.svc.pending_tool_calls(&rig.chat_id).is_empty());
    }

    #[tokio::test]
    async fn turning_a_tool_off_mid_reply_applies_to_the_remaining_calls_even_with_always_allow() {
        let rig = rig(None);
        let p = once_then_text(vec![calc(1), calc(2)]);
        let (svc2, flag2) = (rig.svc.clone(), rig.tools_on.clone());
        let emit: ChatEmitter = Arc::new(move |e: ChatEvent| {
            if let Some(t) = &e.tool {
                if t.status == ToolStatus::Asking {
                    // "Always allow" on the first card, then the tool is turned off.
                    svc2.answer_tool_call(&e.chat_id, &t.call_id, Decision::Always).unwrap();
                }
                if t.status == ToolStatus::Done {
                    flag2.store(false, Ordering::SeqCst);
                }
            }
        });
        rig.svc
            .reply_loop(&p, "", "m", &ModelRef::local("m"), &rig.chat_id, ChatOptions { use_tools: true, ..Default::default() }, settings(), emit, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), 1, "the second call did not run");
        let saved = get_chat(rig.dir.path(), &rig.chat_id).unwrap();
        match &saved.messages[2].parts[1] {
            Part::ToolResult { status, content, .. } => {
                assert_eq!(status, "failed");
                assert!(content.contains("isn't turned on"), "{content}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_reply_saved_after_its_chat_was_deleted_does_not_bring_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let c = save_chat(dir.path(), super::tests::chat(ModelRef::local("q"))).unwrap();
        delete_chat(dir.path(), &c.id).unwrap();
        // The stopped reply's late save.
        let _ = save_chat_exact(dir.path(), c.clone());
        assert!(!chat_file(dir.path(), &c.id).exists());
        assert!(list_chats(dir.path()).unwrap().iter().all(|x| x.id != c.id));
    }

    #[tokio::test]
    async fn deleting_a_chat_forgets_its_always_allow() {
        let rig = rig(None);
        let p = once_then_text(vec![calc(1)]);
        rig.run(&p, Some(Decision::Always), CancellationToken::new()).await.unwrap();
        assert!(rig.svc.approvals.is_always(&rig.chat_id, "calculator"));
        rig.svc.delete_chat(&rig.chat_id).unwrap();
        assert!(!rig.svc.approvals.is_always(&rig.chat_id, "calculator"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_tool_that_takes_over_ten_seconds_is_stopped() {
        let rig = rig(Some(std::time::Duration::from_secs(60)));
        let p = once_then_text(vec![calc(1)]);
        rig.run(&p, Some(Decision::Once), CancellationToken::new()).await.unwrap();
        let saved = rig.saved();
        match &saved.messages[2].parts[0] {
            Part::ToolResult { status, content, .. } => {
                assert_eq!(status, "failed");
                assert!(content.contains("longer than 10 seconds"), "{content}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn stopping_while_a_card_is_open_runs_nothing_and_keeps_the_history_valid() {
        let rig = rig(None);
        let p = once_then_text(vec![calc(1)]);
        let token = CancellationToken::new();
        let t2 = token.clone();
        // No answer: the emitter cancels as soon as the card shows.
        let events = rig.events.clone();
        let emit: ChatEmitter = Arc::new(move |e: ChatEvent| {
            if e.tool.as_ref().is_some_and(|t| t.status == ToolStatus::Asking) {
                t2.cancel();
            }
            events.lock().unwrap().push(e);
        });
        let r = rig
            .svc
            .reply_loop(&p, "", "m", &ModelRef::local("m"), &rig.chat_id, ChatOptions { use_tools: true, ..Default::default() }, settings(), emit, token)
            .await
            .unwrap();
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), 0);
        assert_eq!(r.role, Role::Assistant);
        let saved = rig.saved();
        assert_eq!(saved.messages.last().unwrap().role, Role::Tool);
        assert!(rig.events.lock().unwrap().last().unwrap().done);
    }

    #[test]
    fn a_call_with_no_saved_result_gets_one_so_providers_do_not_refuse_the_history() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = Chat {
            id: "c1".into(),
            title: String::new(),
            project_id: None,
            created_at: String::new(),
            updated_at: String::new(),
            model: ModelRef::local("m"),
            messages: vec![],
            other_messages: vec![],
            instruction_id: None,
            reply_error: None,
        };
        let m = |role, parts| Message {
            id: new_id(),
            role,
            parts,
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: String::new(),
            parent_id: None,
            siblings: vec![],
            note: None,
        };
        c.messages.push(m(Role::User, vec![Part::Text { text: "hi".into() }]));
        c.messages.push(m(
            Role::Assistant,
            vec![Part::ToolCall { id: "a".into(), name: "calculator".into(), summary: String::new(), arguments: "{}".into(), thought_signature: None }],
        ));
        c.messages.push(m(Role::User, vec![Part::Text { text: "again".into() }]));
        let wire = build_wire(dir.path(), &c, None, true);
        assert_eq!(wire[2].role, WireRole::Tool);
        assert_eq!(wire[3].role, WireRole::User);
    }

    #[tokio::test]
    async fn a_model_that_keeps_calling_tools_it_was_not_offered_cannot_loop_forever() {
        // Some servers still report tool calls when no tools were sent (for example a model copying the
        // tool-call style from the history). Those calls must end the reply, not start another round.
        let always_calls = || {
            let n = AtomicUsize::new(0);
            Fake {
                step: Box::new(move |_o, _m| {
                    // Fails (instead of hanging the test run) when the reply keeps going.
                    assert!(n.fetch_add(1, Ordering::SeqCst) < 50, "the reply kept asking the AI");
                    ("Still working.".into(), vec![calc(0)])
                }),
                asked: Mutex::new(vec![]),
            }
        };
        let rig = rig(None);
        let p = always_calls();
        let r = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            rig.run(&p, Some(Decision::Always), CancellationToken::new()),
        )
        .await
        .expect("the reply must end on its own");
        assert!(r.is_ok());
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), tools::MAX_TOOL_CALLS);
        assert_eq!(p.asked.lock().unwrap().len(), tools::MAX_TOOL_CALLS + 1);

        // Tools off for this answer: the first call already ends it, and nothing is recorded as a tool round.
        let off = self::rig(None);
        let p = always_calls();
        let r = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            off.svc.reply_loop(
                &p,
                "",
                "m",
                &ModelRef::local("m"),
                &off.chat_id,
                ChatOptions::default(),
                ToolSettings::default(),
                off.emitter(None),
                CancellationToken::new(),
            ),
        )
        .await
        .expect("the reply must end on its own");
        assert!(r.is_ok());
        assert_eq!(p.asked.lock().unwrap().len(), 1);
        assert_eq!(off.runner.n.load(Ordering::SeqCst), 0);
        assert!(off.saved().messages.iter().all(|m| m.role != Role::Tool));
    }

    #[tokio::test]
    async fn a_late_answer_to_an_old_card_cannot_approve_the_next_one() {
        // Gemini (and some local servers) reuse the same call id every round. A second tap that arrives late
        // (for example from a phone that hadn't seen the first card close) must not approve the next card.
        let rig = rig(None);
        let queue = Mutex::new(VecDeque::from([vec![calc(1)], vec![calc(1)]]));
        let p = Fake {
            step: Box::new(move |_o, _m| match queue.lock().unwrap().pop_front() {
                Some(c) => (String::new(), c),
                None => ("Done.".into(), vec![]),
            }),
            asked: Mutex::new(vec![]),
        };
        let svc = rig.svc.clone();
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec![]));
        let stale_ok: Arc<Mutex<Option<bool>>> = Arc::new(Mutex::new(None));
        let (seen2, stale2) = (seen.clone(), stale_ok.clone());
        let emit: ChatEmitter = Arc::new(move |e: ChatEvent| {
            let Some(t) = e.tool.as_ref().filter(|t| t.status == ToolStatus::Asking) else {
                return;
            };
            let mut seen = seen2.lock().unwrap();
            seen.push(t.call_id.clone());
            if seen.len() == 1 {
                svc.answer_tool_call(&e.chat_id, &t.call_id, Decision::Once).unwrap();
            } else {
                // The late second tap on the first card.
                let late = svc.answer_tool_call(&e.chat_id, &seen[0], Decision::Once);
                *stale2.lock().unwrap() = Some(late.is_ok());
                if late.is_err() {
                    svc.answer_tool_call(&e.chat_id, &t.call_id, Decision::Deny).unwrap();
                }
            }
        });
        rig.svc
            .reply_loop(
                &p,
                "",
                "m",
                &ModelRef::local("m"),
                &rig.chat_id,
                ChatOptions { use_tools: true, ..Default::default() },
                settings(),
                emit,
                CancellationToken::new(),
            )
            .await
            .unwrap();
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert_ne!(seen[0], seen[1], "every card has an id of its own");
        assert_eq!(*stale_ok.lock().unwrap(), Some(false), "the late tap was refused");
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), 1, "only the approved call ran");
    }

    /// A chat showing `U1 → A1 → U2`, with another answer `A1b` to U1 on a second branch.
    fn two_branches(rig: &Rig) -> (String, String) {
        let mut c = get_chat(rig.dir.path(), &rig.chat_id).unwrap();
        let u1 = c.messages[0].id.clone();
        let msg = |role, text: &str, parent: &str| Message {
            id: new_id(),
            role,
            parts: vec![Part::Text { text: text.into() }],
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: now(),
            parent_id: Some(parent.into()),
            siblings: Vec::new(),
            note: None,
        };
        let a1 = msg(Role::Assistant, "first answer", &u1);
        let a1b = msg(Role::Assistant, "other answer", &u1);
        let u2 = msg(Role::User, "and now?", &a1.id);
        let a1b_id = a1b.id.clone();
        c.messages.push(a1);
        c.messages.push(u2);
        c.other_messages.push(a1b);
        save_chat(rig.dir.path(), c).unwrap();
        (u1, a1b_id)
    }

    #[tokio::test]
    async fn moving_to_another_branch_while_a_card_is_open_keeps_the_tool_round_on_its_own_branch() {
        let rig = rig(None);
        let (u1, a1b) = two_branches(&rig);
        let p = once_then_text(vec![calc(1)]);
        let (svc, dir, chat) = (rig.svc.clone(), rig.dir.path().to_path_buf(), rig.chat_id.clone());
        let b = a1b.clone();
        let emit: ChatEmitter = Arc::new(move |e: ChatEvent| {
            if let Some(t) = e.tool.as_ref().filter(|t| t.status == ToolStatus::Asking) {
                // Another device (or a search hit) shows the other branch, then the person answers.
                select_branch(&dir, &chat, &b).unwrap();
                svc.answer_tool_call(&e.chat_id, &t.call_id, Decision::Once).unwrap();
            }
        });
        rig.svc
            .reply_loop(&p, "", "m", &ModelRef::local("m"), &rig.chat_id, ChatOptions { use_tools: true, ..Default::default() }, settings(), emit, CancellationToken::new())
            .await
            .unwrap();
        let shown: Vec<_> = rig.saved().messages.iter().map(|m| m.id.clone()).collect();
        assert_eq!(shown, [u1, a1b], "the branch the person moved to is left as it was");
        assert_eq!(p.asked.lock().unwrap().len(), 1, "the AI isn't asked again with another branch's history");
        // The tool round is kept, linked to its own question.
        let full = load_full(rig.dir.path(), &rig.chat_id).unwrap();
        let tool = arena(&full).find(|m| m.role == Role::Tool).expect("tool results kept");
        let ask = find_message(&full, tool.parent_id.as_deref().unwrap()).unwrap();
        assert!(ask.parts.iter().any(|p| matches!(p, Part::ToolCall { .. })));
        assert_eq!(find_message(&full, ask.parent_id.as_deref().unwrap()).unwrap().role, Role::User);
    }

    #[tokio::test]
    async fn moving_to_another_branch_while_the_ai_writes_asks_nothing() {
        let rig = rig(None);
        let (u1, a1b) = two_branches(&rig);
        let (dir, chat, b) = (rig.dir.path().to_path_buf(), rig.chat_id.clone(), a1b.clone());
        let first = std::sync::atomic::AtomicBool::new(true);
        let p = Fake {
            step: Box::new(move |_o, _m| {
                if first.swap(false, Ordering::SeqCst) {
                    select_branch(&dir, &chat, &b).unwrap();
                    (String::new(), vec![calc(1)])
                } else {
                    ("Done.".into(), vec![])
                }
            }),
            asked: Mutex::new(vec![]),
        };
        rig.run(&p, Some(Decision::Once), CancellationToken::new()).await.unwrap();
        assert_eq!(rig.runner.n.load(Ordering::SeqCst), 0, "no card for a branch that isn't shown");
        assert!(!rig.events.lock().unwrap().iter().any(|e| e.tool.as_ref().is_some_and(|t| t.status == ToolStatus::Asking)));
        let shown: Vec<_> = rig.saved().messages.iter().map(|m| m.id.clone()).collect();
        assert_eq!(shown, [u1, a1b]);
    }

    // ---------- P34: MCP tools go through the same card ----------

    async fn mcp_rig() -> (Rig, std::path::PathBuf, crate::mcp::ExposedTool) {
        let rig = rig(None);
        let log = rig.dir.path().join("mcp-starts.log");
        let m = rig.svc.mcp();
        let s = m.add(crate::mcp::tests::fake_new("Notes", &log, vec![])).await.unwrap();
        m.check(&s.id).await.unwrap();
        let echo = m.offered().into_iter().find(|t| t.tool == "echo").unwrap();
        (rig, log, echo)
    }

    fn starts(log: &Path) -> usize {
        std::fs::read_to_string(log).map(|t| t.lines().count()).unwrap_or(0)
    }

    fn echo_call(t: &crate::mcp::ExposedTool) -> ToolCall {
        ToolCall { id: "m1".into(), name: t.exposed.clone(), arguments: r#"{"text":"hello"}"#.into(), thought_signature: None }
    }

    #[tokio::test]
    async fn p34_an_mcp_tool_asks_first_names_the_connection_and_does_not_start_when_declined() {
        let (rig, log, echo) = mcp_rig().await;
        assert_eq!(starts(&log), 1, "only the check so far");
        let p = once_then_text(vec![echo_call(&echo)]);
        let r = rig.run(&p, Some(Decision::Deny), CancellationToken::new()).await.unwrap();
        assert_eq!(r.role, Role::Assistant);
        assert!(p.asked.lock().unwrap()[0].0 >= 1, "the model was offered the connection's tool");
        let card = rig.events.lock().unwrap().iter().find_map(|e| e.tool.clone().filter(|t| t.status == ToolStatus::Asking)).unwrap();
        assert_eq!(card.server.as_deref(), Some("Notes"));
        assert!(card.summary.starts_with("Use echo from Notes") && card.summary.contains("text: hello"), "{}", card.summary);
        assert_eq!(starts(&log), 1, "declined: the program was never started for the call");
        let saved = rig.saved();
        let tool_msg = saved.messages.iter().find(|m| m.role == Role::Tool).unwrap();
        assert!(matches!(&tool_msg.parts[0], Part::ToolResult { status, content, .. } if status == "declined" && content == tools::DECLINED));
    }

    #[tokio::test]
    async fn p34_after_allow_once_the_program_starts_and_the_result_reaches_the_model() {
        let (rig, log, echo) = mcp_rig().await;
        let p = once_then_text(vec![echo_call(&echo)]);
        rig.run(&p, Some(Decision::Once), CancellationToken::new()).await.unwrap();
        assert_eq!(starts(&log), 2);
        let saved = rig.saved();
        let tool_msg = saved.messages.iter().find(|m| m.role == Role::Tool).unwrap();
        assert!(matches!(&tool_msg.parts[0], Part::ToolResult { status, content, .. } if status == "done" && content == "echo: hello"));
        // Chats that do not turn Tools on never see the connection's tools.
        let p2 = Fake { step: Box::new(|_, _| ("hi".into(), vec![])), asked: Mutex::new(vec![]) };
        rig.svc
            .reply_loop(&p2, "", "m", &ModelRef::local("m"), &rig.chat_id, ChatOptions::default(), ToolSettings::default(), rig.emitter(None), CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(p2.asked.lock().unwrap()[0].0, 0);
    }

    #[tokio::test]
    async fn p34_allow_without_asking_is_per_tool_and_everything_else_still_asks() {
        let (rig, log, echo) = mcp_rig().await;
        rig.svc.mcp().set_tool_policy(&echo.server_id, "echo", true).unwrap();
        let echo = rig.svc.mcp().offered().into_iter().find(|t| t.tool == "echo").unwrap();
        let p = once_then_text(vec![echo_call(&echo)]);
        rig.run(&p, None, CancellationToken::new()).await.unwrap();
        assert_eq!(starts(&log), 2);
        assert!(rig.events.lock().unwrap().iter().all(|e| e.tool.as_ref().is_none_or(|t| t.status != ToolStatus::Asking)));
        let env_tool = rig.svc.mcp().offered().into_iter().find(|t| t.tool == "show_env").unwrap();
        assert!(!env_tool.allow_without_asking);
    }

    #[tokio::test]
    async fn p34_a_tool_switched_to_ask_every_time_mid_reply_asks_instead_of_running() {
        let (rig, log, echo) = mcp_rig().await;
        rig.svc.mcp().set_tool_policy(&echo.server_id, "echo", true).unwrap();
        let echo = rig.svc.mcp().offered().into_iter().find(|t| t.tool == "echo").unwrap();
        // The reply starts with the tool allowed; while the model is answering, the person switches it back.
        let mcp = rig.svc.mcp().clone();
        let (server_id, calls) = (echo.server_id.clone(), vec![echo_call(&echo)]);
        let queue = Mutex::new(VecDeque::from([calls]));
        let p = Fake {
            step: Box::new(move |_o, _m| match queue.lock().unwrap().pop_front() {
                Some(c) => {
                    mcp.set_tool_policy(&server_id, "echo", false).unwrap();
                    (String::new(), c)
                }
                None => ("Done.".into(), vec![]),
            }),
            asked: Mutex::new(vec![]),
        };
        rig.run(&p, Some(Decision::Deny), CancellationToken::new()).await.unwrap();
        assert!(
            rig.events.lock().unwrap().iter().any(|e| e.tool.as_ref().is_some_and(|t| t.status == ToolStatus::Asking)),
            "the card was shown"
        );
        assert_eq!(starts(&log), 1, "nothing was started without an answer");
    }
}

#[cfg(test)]
mod picture_tests {
    use super::*;
    use crate::providers::ProviderKind;
    use crate::secrets::MemoryStore;
    use base64::Engine;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x04\x00\x00\x00\x04\x00\x08\x06\x00\x00\x00fakepicture";

    struct Rig {
        dir: tempfile::TempDir,
        svc: Arc<ChatService>,
        server: MockServer,
        chat_id: String,
    }

    async fn rig() -> Rig {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"data":[{"id":"gpt-4o"}]})))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/images/generations"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{"b64_json": base64::engine::general_purpose::STANDARD.encode(PNG)}]
            })))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(MemoryStore::default());
        let providers = Arc::new(ProviderService::new(dir.path(), store.clone()));
        providers
            .connect_provider(ProviderKind::Openai, "", Some(&server.uri()), "sk-test")
            .await
            .unwrap();
        let svc = Arc::new(
            ChatService::new(dir.path(), providers, store, Arc::new(|| "http://127.0.0.1:1".to_string()))
                .with_settings_source(|_| ToolSettings {
                    make_picture: true,
                    image_provider: "openai".into(),
                    image_model: "gpt-image-2.6-flare".into(),
                    ..Default::default()
                }),
        );
        let chat = save_chat(
            dir.path(),
            Chat {
                id: String::new(),
                title: "New chat".into(),
                project_id: None,
                created_at: String::new(),
                updated_at: String::new(),
                model: ModelRef::local("m"),
                messages: vec![],
                other_messages: vec![],
                reply_error: None,
                instruction_id: None,
            },
        )
        .unwrap();
        Rig { dir, svc, server, chat_id: chat.id }
    }

    async fn image_requests(server: &MockServer) -> usize {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/images/generations")
            .count()
    }

    #[tokio::test]
    async fn make_a_picture_stores_it_as_a_chat_attachment() {
        let r = rig().await;
        let answer = r.svc.make_picture(&r.chat_id, "a red fox", "openai", "gpt-image-2.6-flare").await.unwrap();
        let Part::Image { file, mime } = &answer.parts[0] else { panic!("no picture") };
        assert_eq!(mime, "image/png");
        assert!(file.starts_with(&format!("attachments/{}/", r.chat_id)), "{file}");
        assert_eq!(std::fs::read(r.dir.path().join("chats").join(file)).unwrap(), PNG);
        let chat = get_chat(r.dir.path(), &r.chat_id).unwrap();
        assert_eq!(chat.messages.len(), 2);
        assert_eq!(chat.title, "a red fox");
        assert_eq!(answer.model.as_ref().unwrap().provider, "openai");
        // A model that isn't a picture model, and an empty description, are refused before anything is sent.
        assert!(r.svc.make_picture(&r.chat_id, "x", "openai", "gpt-4o").await.is_err());
        assert!(r.svc.make_picture(&r.chat_id, "  ", "openai", "gpt-image-2.6-flare").await.is_err());
        assert_eq!(image_requests(&r.server).await, 1);
    }

    fn call(prompt: &str) -> ToolCall {
        ToolCall {
            id: "p1".into(),
            name: "make_picture".into(),
            arguments: serde_json::json!({"prompt": prompt}).to_string(),
            thought_signature: None,
        }
    }

    fn emitter(svc: &Arc<ChatService>, answer: Decision, cards: &Arc<Mutex<Vec<ToolEvent>>>) -> ChatEmitter {
        let (svc, cards) = (svc.clone(), cards.clone());
        Arc::new(move |e: ChatEvent| {
            if let Some(t) = e.tool {
                if t.status == ToolStatus::Asking {
                    svc.answer_tool_call(&e.chat_id, &t.call_id, answer).unwrap();
                }
                cards.lock().unwrap().push(t);
            }
        })
    }

    #[tokio::test]
    async fn a_picture_can_be_read_back_but_nothing_else_can() {
        let r = rig().await;
        let answer = r.svc.make_picture(&r.chat_id, "a red fox", "openai", "gpt-image-2.6-flare").await.unwrap();
        let Part::Image { file, .. } = &answer.parts[0] else { panic!() };
        let got = read_attachment(r.dir.path(), &r.chat_id, file).unwrap();
        assert_eq!(got.mime, "image/png");
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(got.data).unwrap(), PNG);
        for bad in ["../config/providers.json", "attachments/other/x.png", "attachments/../x", "/etc/passwd"] {
            assert!(read_attachment(r.dir.path(), &r.chat_id, bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn the_picture_tool_asks_with_the_cost_and_runs_only_when_allowed() {
        let r = rig().await;
        let cards = Arc::new(Mutex::new(Vec::new()));
        let token = CancellationToken::new();

        // Declined: no request leaves the computer.
        let em = emitter(&r.svc, Decision::Deny, &cards);
        let (status, _, att) = r.svc.handle_call(&r.chat_id, "m1", &call("a fox"), &[], &em, &token, true).await.unwrap();
        assert_eq!(status, ToolStatus::Declined);
        assert!(att.is_empty());
        assert_eq!(image_requests(&r.server).await, 0);
        let asking = cards.lock().unwrap().iter().find(|c| c.status == ToolStatus::Asking).cloned().unwrap();
        assert!(asking.summary.contains(crate::images::PRICE_NOT_CONFIRMED) && asking.summary.contains("paid"), "{}", asking.summary);

        // Allowed once: the picture is made and handed back as an attachment.
        let em = emitter(&r.svc, Decision::Once, &cards);
        let (status, _, att) = r.svc.handle_call(&r.chat_id, "m1", &call("a fox"), &[], &em, &token, true).await.unwrap();
        assert_eq!(status, ToolStatus::Done);
        assert_eq!(att[0].bytes, PNG);
        assert_eq!(image_requests(&r.server).await, 1);

        // "Always allow" never skips the card for a paid picture.
        cards.lock().unwrap().clear();
        let em = emitter(&r.svc, Decision::Deny, &cards);
        let (status, ..) = r.svc.handle_call(&r.chat_id, "m2", &ToolCall { id: "p2".into(), ..call("again") }, &[], &em, &token, true).await.unwrap();
        assert_eq!(status, ToolStatus::Declined);
        assert!(cards.lock().unwrap().iter().any(|c| c.status == ToolStatus::Asking));
    }

    #[tokio::test]
    async fn a_device_without_permission_gets_no_pictures_and_no_card() {
        let r = rig().await;
        let cards = Arc::new(Mutex::new(Vec::new()));
        let em = emitter(&r.svc, Decision::Once, &cards);
        let (status, text, att) = r
            .svc
            .handle_call(&r.chat_id, "m1", &call("a fox"), &[], &em, &CancellationToken::new(), false)
            .await
            .unwrap();
        assert_eq!(status, ToolStatus::Failed);
        assert_eq!(text, crate::remote::DEVICES_CLOUD_REFUSED);
        assert!(att.is_empty() && cards.lock().unwrap().is_empty());
        assert_eq!(image_requests(&r.server).await, 0);
    }
}
