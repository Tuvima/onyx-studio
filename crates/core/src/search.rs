//! Search across all chats. A small local index lives in `<data>/index/chat-search.json`: the words of every
//! message of every branch, kept up to date each time a chat is saved and rebuilt from the chats when it is
//! missing or unreadable. It never leaves this computer.
//!
//! Why not SQLite FTS5: the bundled SQLite needs a C compiler for every phone and desktop target, adds about
//! a megabyte to the app, and a personal chat history (thousands of messages) is searched by a plain scan in a
//! few milliseconds. Matching is case-insensitive and every word you type must appear in the message.

use crate::chats::{Chat, Role};
use crate::error::Result;
use crate::store::{load_json, save_json};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const VERSION: u32 = 1;
const MAX_TERMS: usize = 8;
const MAX_TERM_CHARS: usize = 100;
const PER_CHAT: usize = 5;
const CONTEXT_BEFORE: usize = 40;
const CONTEXT_AFTER: usize = 80;

/// One search at a time touches the index file.
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    version: u32,
    chats: BTreeMap<String, IndexedChat>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexedChat {
    title: String,
    updated_at: String,
    messages: Vec<IndexedMessage>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexedMessage {
    id: String,
    /// `user` or `assistant`.
    role: String,
    created_at: String,
    text: String,
}

/// One search result: a message (or only the title) of a chat, with the matching words marked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub chat_id: String,
    pub chat_title: String,
    /// The message to open; missing when only the chat's title matched.
    pub message_id: Option<String>,
    /// `user` or `assistant` (empty for a title match).
    pub role: String,
    /// The text before, at and after the first match.
    pub before: String,
    pub matched: String,
    pub after: String,
    /// When the message was written (the chat's last change for a title match).
    pub date: String,
}

fn index_path(app: &Path) -> PathBuf {
    app.join("index").join("chat-search.json")
}

fn fold_char(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

fn fold(text: &str) -> Vec<char> {
    text.chars().map(fold_char).collect()
}

fn find_from(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() || from > hay.len() - needle.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()] == *needle)
}

fn terms(query: &str) -> Vec<Vec<char>> {
    query
        .split_whitespace()
        .take(MAX_TERMS)
        .map(|t| fold(&t.chars().take(MAX_TERM_CHARS).collect::<String>()))
        .collect()
}

fn plain_text(chat_message: &crate::chats::Message) -> String {
    chat_message
        .parts
        .iter()
        .filter_map(|p| match p {
            crate::chats::Part::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn indexed(chat: &Chat) -> IndexedChat {
    let mut all: Vec<&crate::chats::Message> = chat
        .messages
        .iter()
        .chain(chat.other_messages.iter())
        .collect();
    all.sort_by(|a, b| (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id)));
    IndexedChat {
        title: chat.title.clone(),
        updated_at: chat.updated_at.clone(),
        messages: all
            .into_iter()
            .filter(|m| m.role != Role::System)
            .map(|m| IndexedMessage {
                id: m.id.clone(),
                role: if m.role == Role::User {
                    "user"
                } else {
                    "assistant"
                }
                .into(),
                created_at: m.created_at.clone(),
                text: plain_text(m),
            })
            .filter(|m| !m.text.trim().is_empty())
            .collect(),
    }
}

fn load_index(app: &Path) -> Option<Index> {
    let idx: Index = load_json(&index_path(app)).ok()?;
    (idx.version == VERSION).then_some(idx)
}

/// Rebuilds the whole index from the chats on disk.
pub fn rebuild(app: &Path) -> Result<()> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    rebuild_locked(app).map(|_| ())
}

fn rebuild_locked(app: &Path) -> Result<Index> {
    let mut idx = Index {
        version: VERSION,
        chats: BTreeMap::new(),
    };
    for s in crate::chats::list_chats(app)? {
        if let Ok(chat) = crate::chats::load_full(app, &s.id) {
            idx.chats.insert(chat.id.clone(), indexed(&chat));
        }
    }
    save_json(&index_path(app), &idx)?;
    Ok(idx)
}

/// Records a saved chat. If the index cannot be updated it is thrown away so the next search rebuilds it.
pub fn index_chat(app: &Path, chat: &Chat) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut idx) = load_index(app) else {
        // No index yet: the next search builds it from the chats (this one is already on disk).
        return;
    };
    idx.chats.insert(chat.id.clone(), indexed(chat));
    if save_json(&index_path(app), &idx).is_err() {
        let _ = std::fs::remove_file(index_path(app));
    }
}

/// Forgets a deleted chat.
pub fn remove_chat(app: &Path, chat_id: &str) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut idx) = load_index(app) else {
        return;
    };
    if idx.chats.remove(chat_id).is_some() && save_json(&index_path(app), &idx).is_err() {
        let _ = std::fs::remove_file(index_path(app));
    }
}

/// Finds chats and messages containing every word of `query`. Newest chats first; up to five messages per
/// chat and `limit` results in all. Branches that are not shown are searched too: opening one shows it.
pub fn search_chats(app: &Path, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
    let words = terms(query);
    if words.is_empty() || words.iter().all(|w| w.is_empty()) {
        return Ok(Vec::new());
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let idx = match load_index(app) {
        Some(i) => i,
        None => rebuild_locked(app)?,
    };
    let mut chats: Vec<(&String, &IndexedChat)> = idx.chats.iter().collect();
    chats.sort_by(|a, b| b.1.updated_at.cmp(&a.1.updated_at));
    let mut hits = Vec::new();
    'chats: for (id, chat) in chats {
        let title = fold(&chat.title);
        if words.iter().all(|w| find_from(&title, w, 0).is_some()) {
            hits.push(SearchHit {
                chat_id: id.clone(),
                chat_title: chat.title.clone(),
                message_id: None,
                role: String::new(),
                before: String::new(),
                matched: String::new(),
                after: String::new(),
                date: chat.updated_at.clone(),
            });
        }
        let mut in_chat = 0;
        for m in chat.messages.iter().rev() {
            if in_chat >= PER_CHAT {
                break;
            }
            let hay = fold(&m.text);
            if !words.iter().all(|w| find_from(&hay, w, 0).is_some()) {
                continue;
            }
            let (pos, len) = words
                .iter()
                .filter_map(|w| find_from(&hay, w, 0).map(|p| (p, w.len())))
                .min_by_key(|(p, _)| *p)
                .expect("at least one word matched");
            let original: Vec<char> = m.text.chars().collect();
            let start = pos.saturating_sub(CONTEXT_BEFORE);
            let end = (pos + len + CONTEXT_AFTER).min(original.len());
            let piece = |a: usize, b: usize| -> String {
                original[a..b]
                    .iter()
                    .map(|c| if c.is_control() { ' ' } else { *c })
                    .collect()
            };
            let before = format!("{}{}", if start > 0 { "…" } else { "" }, piece(start, pos));
            let after = format!(
                "{}{}",
                piece((pos + len).min(original.len()), end),
                if end < original.len() { "…" } else { "" }
            );
            hits.push(SearchHit {
                chat_id: id.clone(),
                chat_title: chat.title.clone(),
                message_id: Some(m.id.clone()),
                role: m.role.clone(),
                before,
                matched: piece(pos, (pos + len).min(original.len())),
                after,
                date: m.created_at.clone(),
            });
            in_chat += 1;
            if hits.len() >= limit {
                break 'chats;
            }
        }
        if hits.len() >= limit {
            break;
        }
    }
    hits.truncate(limit);
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chats::{save_chat, Chat, Message, ModelRef, Part};

    fn msg(id: &str, role: Role, text: &str, at: &str) -> Message {
        Message {
            id: id.into(),
            role,
            parts: vec![Part::Text { text: text.into() }],
            model: None,
            stats: None,
            reasoning: None,
            reasoning_ms: None,
            created_at: at.into(),
            parent_id: None,
            siblings: vec![],
            note: None,
        }
    }

    fn chat(title: &str, messages: Vec<Message>) -> Chat {
        Chat {
            id: String::new(),
            title: title.into(),
            project_id: None,
            created_at: String::new(),
            updated_at: String::new(),
            model: ModelRef::local("m"),
            messages,
            other_messages: vec![],
            instruction_id: None,
            reply_error: None,
        }
    }

    #[test]
    fn finds_messages_with_a_snippet_and_the_matching_words_marked() {
        let dir = tempfile::tempdir().unwrap();
        let c = save_chat(
            dir.path(),
            chat(
                "Garden plans",
                vec![
                    msg(
                        "m1",
                        Role::User,
                        "When should I plant tomatoes this year?",
                        "2026-01-01T00:00:00Z",
                    ),
                    msg(
                        "m2",
                        Role::Assistant,
                        "After the last frost, usually May.",
                        "2026-01-01T00:00:01Z",
                    ),
                ],
            ),
        )
        .unwrap();
        let hits = search_chats(dir.path(), "TOMATOES", 10).unwrap();
        assert_eq!(hits.len(), 1);
        let h = &hits[0];
        assert_eq!(h.chat_id, c.id);
        assert_eq!(h.chat_title, "Garden plans");
        assert_eq!(h.message_id.as_deref(), Some("m1"));
        assert_eq!(h.matched, "tomatoes");
        assert_eq!(h.before, "When should I plant ");
        assert_eq!(h.after, " this year?");
        assert!(search_chats(dir.path(), "tomatoes frost", 10)
            .unwrap()
            .is_empty());
        assert!(search_chats(dir.path(), "   ", 10).unwrap().is_empty());
    }

    #[test]
    fn index_follows_saves_and_deletes_and_is_rebuilt_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let c = save_chat(
            dir.path(),
            chat(
                "One",
                vec![msg("a", Role::User, "alpha beta", "2026-01-01T00:00:00Z")],
            ),
        )
        .unwrap();
        // First search builds the index from the chats on disk.
        assert_eq!(search_chats(dir.path(), "alpha", 10).unwrap().len(), 1);
        assert!(index_path(dir.path()).exists());
        // A later save is picked up without a rebuild.
        let mut again = crate::chats::get_chat(dir.path(), &c.id).unwrap();
        again.messages.push(msg(
            "b",
            Role::Assistant,
            "gamma delta",
            "2026-01-01T00:00:01Z",
        ));
        save_chat(dir.path(), again).unwrap();
        assert_eq!(search_chats(dir.path(), "gamma", 10).unwrap().len(), 1);
        // Missing or damaged index: rebuilt.
        std::fs::remove_file(index_path(dir.path())).unwrap();
        assert_eq!(search_chats(dir.path(), "gamma", 10).unwrap().len(), 1);
        std::fs::write(index_path(dir.path()), b"not json").unwrap();
        assert_eq!(search_chats(dir.path(), "alpha", 10).unwrap().len(), 1);
        // Deleting the chat removes it from results.
        crate::chats::delete_chat(dir.path(), &c.id).unwrap();
        assert!(search_chats(dir.path(), "alpha", 10).unwrap().is_empty());
    }

    #[test]
    fn title_matches_come_first_and_long_texts_are_cut_around_the_match() {
        let dir = tempfile::tempdir().unwrap();
        let long = format!("{} needle {}", "x ".repeat(100), "y ".repeat(100));
        save_chat(
            dir.path(),
            chat(
                "Needle notes",
                vec![msg("m", Role::User, &long, "2026-01-01T00:00:00Z")],
            ),
        )
        .unwrap();
        let hits = search_chats(dir.path(), "needle", 10).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].message_id, None);
        let h = &hits[1];
        assert!(h.before.starts_with('…') && h.after.ends_with('…'));
        assert!(
            h.before.chars().count() <= CONTEXT_BEFORE + 1
                && h.after.chars().count() <= CONTEXT_AFTER + 1
        );
        assert_eq!(h.matched, "needle");
    }

    #[test]
    fn messages_on_other_branches_are_searchable() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = chat(
            "Branches",
            vec![msg(
                "q",
                Role::User,
                "first wording",
                "2026-01-01T00:00:00Z",
            )],
        );
        c.other_messages = vec![msg(
            "q2",
            Role::User,
            "second wording zebra",
            "2026-01-01T00:00:05Z",
        )];
        save_chat(dir.path(), c).unwrap();
        let hits = search_chats(dir.path(), "zebra", 10).unwrap();
        assert_eq!(hits[0].message_id.as_deref(), Some("q2"));
    }
}
