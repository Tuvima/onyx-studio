//! Chats and projects, stored provider-neutral so a conversation can switch between the local AI and any
//! cloud model. One JSON file per chat in `<data>/chats/<id>.json`, projects in `<data>/chats/projects.json`,
//! project files in `<data>/chats/files/<project id>/`, pictures and documents sent in a chat in
//! `<data>/chats/attachments/<chat id>/`.

use crate::chat_stream::{
    degrade_images, Batcher, ChatEvent, ChatOptions, Delta, Stats, WireMessage, WirePart, WireRole,
};
use crate::error::{ApiError, OnyxError, Result};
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
    pub messages: Vec<Message>,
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

/// One chat with its messages.
pub fn get_chat(app: &Path, id: &str) -> Result<Chat> {
    check_id(id)?;
    let path = chat_file(app, id);
    if !path.exists() {
        return Err(OnyxError::NotFound(
            "That chat doesn't exist any more.".into(),
        ));
    }
    load_json::<Option<Chat>>(&path)?
        .ok_or_else(|| OnyxError::NotFound("That chat doesn't exist any more.".into()))
}

/// Saves a chat. An empty id makes a new chat. Returns the saved chat.
pub fn save_chat(app: &Path, mut chat: Chat) -> Result<Chat> {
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
        load_json::<Option<Chat>>(&chat_file(app, &chat.id))?
    } else {
        None
    };
    sanitize_file_parts(&mut chat, stored.as_ref())?;
    save_json(&chat_file(app, &chat.id), &chat)?;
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

/// Keeps stored messages' files as they are on disk and refuses any other file reference that is not a plain
/// attachment of this chat, so a client can't make the host read arbitrary files.
fn sanitize_file_parts(chat: &mut Chat, stored: Option<&Chat>) -> Result<()> {
    let chat_id = chat.id.clone();
    for msg in &mut chat.messages {
        let old: Vec<&Part> = stored
            .and_then(|c| c.messages.iter().find(|m| m.id == msg.id))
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
                Part::Text { .. } => continue,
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
    match std::fs::remove_file(chat_file(app, id)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let files = chats_dir(app).join("attachments").join(id);
    if files.is_dir() {
        std::fs::remove_dir_all(files)?;
    }
    Ok(())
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
    let mut out = Vec::new();
    if let Some(p) = project.filter(|p| !p.instructions.trim().is_empty()) {
        out.push(WireMessage::text(WireRole::System, p.instructions.clone()));
    }
    let mut first_user = true;
    for m in &chat.messages {
        let role = match m.role {
            Role::User => WireRole::User,
            Role::Assistant => WireRole::Assistant,
            Role::System => WireRole::System,
        };
        let mut parts = Vec::new();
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
            parts.push(match p {
                Part::Text { text } => WirePart::Text(text.clone()),
                Part::Image { file, mime } => {
                    let name = file.rsplit('/').next().unwrap_or(file);
                    file_part(app, file, name, mime, true)
                }
                Part::Document { file, name, mime } => file_part(app, file, name, mime, false),
            });
        }
        out.push(WireMessage { role, parts });
    }
    if !reads_images {
        degrade_images(&mut out);
    }
    out
}

fn provider_reads_images(provider: &str, model: &str) -> bool {
    provider == "local"
        || provider == "anthropic"
        || provider == "gemini"
        || guess_reads_images(model)
}

// ---------- sending ----------

/// Callback receiving chat events.
pub type ChatEmitter = Arc<dyn Fn(ChatEvent) + Send + Sync>;

/// Sends messages and streams answers.
pub struct ChatService {
    app: PathBuf,
    providers: Arc<ProviderService>,
    secrets: Arc<dyn SecretStore>,
    local_base: Arc<dyn Fn() -> String + Send + Sync>,
    active: Mutex<HashMap<String, CancellationToken>>,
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
            secrets,
            local_base,
            active: Mutex::new(HashMap::new()),
        }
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

    /// Adds the user's message, streams the answer from the chat's model and saves it.
    /// Events go to `emit` (batched, at most one per 50 ms). Returns the saved answer.
    pub async fn send_message(
        &self,
        chat_id: &str,
        parts: Vec<IncomingPart>,
        options: ChatOptions,
        emit: ChatEmitter,
    ) -> Result<Message> {
        let mut chat = get_chat(&self.app, chat_id)?;
        let token = CancellationToken::new();
        {
            let mut active = self.active.lock().unwrap();
            if active.contains_key(chat_id) {
                return Err(OnyxError::Invalid(
                    "Wait for the current answer to finish, or press Stop.".into(),
                ));
            }
            active.insert(chat_id.to_string(), token.clone());
        }
        let _guard = ActiveGuard {
            svc: self,
            chat_id: chat_id.to_string(),
        };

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
        chat.messages.push(Message {
            id: new_id(),
            role: Role::User,
            parts: stored,
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: now(),
        });
        let chat = save_chat(&self.app, chat)?;

        let project = match &chat.project_id {
            Some(id) => list_projects(&self.app)?.into_iter().find(|p| &p.id == id),
            None => None,
        };
        let model_ref = chat.model.clone();
        let reads_images = provider_reads_images(&model_ref.provider, &model_ref.model);
        let wire = build_wire(&self.app, &chat, project.as_ref(), reads_images);

        let (provider, key, model_name): (Box<dyn Provider>, String, String) =
            if model_ref.provider == "local" {
                let p = Local::new(&(self.local_base)());
                let key = self.secrets.get(BASALT_KEY_ACCOUNT).unwrap_or_default();
                let name = if model_ref.model.is_empty() {
                    p.list_models(&key)
                        .await?
                        .into_iter()
                        .next()
                        .map(|m| m.id)
                        .ok_or_else(|| {
                            OnyxError::Server("Your AI isn't running. Start it first.".into())
                        })?
                } else {
                    model_ref.model.clone()
                };
                (Box::new(p), key, name)
            } else {
                let (p, key) = self.providers.resolve(&model_ref.provider)?;
                (p, key, model_ref.model.clone())
            };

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
            });
        };
        let result = provider
            .stream_chat(
                &key,
                &model_name,
                &wire,
                &options,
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
        let tokens = match &result {
            Ok(o) => o.tokens.unwrap_or(pieces),
            Err(_) => pieces,
        };
        let failure = match &result {
            Ok(_) | Err(OnyxError::Cancelled) => None,
            Err(e) => Some(ApiError {
                code: e.code().into(),
                message: e.message(),
                fix: e.fix(),
            }),
        };
        let stats = first.map(|f| {
            let gen_s = f.elapsed().as_secs_f64().max(0.001);
            Stats {
                tokens,
                tok_s: tokens as f64 / gen_s,
                ttft_s: f.duration_since(started).as_secs_f64(),
            }
        });
        let finish = |delta: Delta| ChatEvent {
            chat_id: chat_id.into(),
            message_id: message_id.clone(),
            delta: delta.text,
            reasoning_delta: delta.reasoning,
            done: true,
            stats: stats.clone(),
            error: failure.clone(),
        };
        emit(finish(rest.unwrap_or_default()));

        if text.is_empty() && reasoning.is_empty() {
            return match result {
                Err(e) => Err(e),
                Ok(_) => Err(OnyxError::Provider(
                    "The model sent back an empty answer. Try again.".into(),
                )),
            };
        }
        let mut chat = get_chat(&self.app, chat_id)?;
        let msg = Message {
            id: message_id.clone(),
            role: Role::Assistant,
            parts: vec![Part::Text { text }],
            model: Some(model_ref),
            stats,
            reasoning: (!reasoning.is_empty()).then_some(reasoning),
            reasoning_ms,
            created_at: now(),
        };
        chat.messages.push(msg.clone());
        save_chat(&self.app, chat)?;
        match result {
            Err(e) if !matches!(e, OnyxError::Cancelled) => Err(e),
            _ => Ok(msg),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryStore;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn chat(model: ModelRef) -> Chat {
        Chat {
            id: String::new(),
            title: String::new(),
            project_id: None,
            created_at: String::new(),
            updated_at: String::new(),
            model,
            messages: vec![],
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
}
