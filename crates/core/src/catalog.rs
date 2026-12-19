//! P5: the model catalog. Merges Basalt's official list, Onyx picks, Hugging Face file listings,
//! community uploads and models the user added by link.

use crate::error::{OnyxError, Result};
use crate::secrets::{hf_token, SecretStore};
use crate::store::{load_json, save_json};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Basalt's own model list, embedded as a fallback.
pub const EMBEDDED_BASALT_MODELS: &str = include_str!("../catalog/basalt-models.json");
/// What Basalt's list does not say (thinking, tools, task, base model), embedded. P28.
pub const EMBEDDED_OVERRIDES: &str = include_str!("../catalog/catalog-overrides.json");
/// The Onyx picks, embedded as a fallback.
pub const EMBEDDED_CATALOG: &str = include_str!("../catalog/catalog.json");
/// Where a fresher copy of the Onyx picks lives.
pub const CATALOG_URL: &str =
    "https://raw.githubusercontent.com/Tuvima/onyx-studio/main/crates/core/catalog/catalog.json";
/// Hugging Face.
pub const HF_BASE: &str = "https://huggingface.co";
/// How long a fetched listing stays fresh.
pub const CACHE_SECS: u64 = 24 * 60 * 60;
/// Message shown for models that only come as GGUF files.
pub const GGUF_MESSAGE: &str =
    "This model is made for other apps like LM Studio. Basalt can't run it yet.";
/// Message shown for links that are not Hugging Face links.
pub const NOT_HF_MESSAGE: &str = "Paste a Hugging Face model link.";
/// Where Basalt's model guides live.
pub const GUIDE_BASE: &str = "https://github.com/jesdga/basalt/blob/main/docs/models/";

// ---------- types ----------

/// Where a model came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    OnyxPick,
    BasaltOfficial,
    Community,
    AddedByMe,
}

/// What a model can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ability {
    Text,
    Pictures,
    Video,
    LongDocuments,
    /// Can think before it answers (Hugging Face: Reasoning).
    Reasoning,
    /// Can call tools (Hugging Face: Tools).
    Tools,
}

/// Mixture-of-experts or dense.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelKind {
    Moe,
    Dense,
}

/// One `.basalt` file of a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFile {
    pub name: String,
    pub size: u64,
    /// Lowercase hex SHA-256; empty when not known yet.
    pub sha256: String,
}

/// A downloadable version of a model: one file, or several numbered parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pack {
    /// Name of the first part (the one handed to Basalt).
    pub file: String,
    pub parts: Vec<PackFile>,
    pub total_size: u64,
    pub quant: String,
}

/// One model in the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    pub id: String,
    pub name: String,
    pub maker: String,
    pub description: String,
    pub source: Source,
    pub repo: String,
    pub abilities: Vec<Ability>,
    pub max_context: u64,
    pub kind: ModelKind,
    pub packs: Vec<Pack>,
    pub recommended_for_vram_gib: Option<u32>,
    pub guide_url: Option<String>,
    /// The Hugging Face task in its own words, e.g. "Image-Text-to-Text" (from the overrides file).
    #[serde(default)]
    pub task: Option<String>,
    /// The model this one was made from, e.g. "Qwen/Qwen4-35B-A3B" (from the overrides file).
    #[serde(default)]
    pub base_model: Option<String>,
    /// Hugging Face downloads of the repository (when known; shown in the list).
    #[serde(default)]
    pub downloads: Option<u64>,
    /// RFC 3339 time of the repository's last change (when known).
    #[serde(default)]
    pub updated: Option<String>,
    /// 0.8: every upload that holds exactly the same files (same sizes and SHA-256), the shown one first.
    /// Empty when there is only one.
    #[serde(default)]
    pub uploads: Vec<Upload>,
    /// Community versions only: the model this is a version of (an id in the list, such as the official
    /// `Qwen4-35B-A3B`, or else the original repository the versions share), so the list can show one row per model.
    #[serde(default)]
    pub family: Option<String>,
}

/// One Hugging Face repository that holds the files of a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    pub repo: String,
    pub uploader: String,
    pub downloads: Option<u64>,
    pub updated: Option<String>,
}

/// What Hugging Face says about a repository in a list answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoStats {
    pub downloads: Option<u64>,
    pub updated: Option<String>,
    /// The model the repository was made from (Hugging Face's `base_model`), when known.
    #[serde(default)]
    pub base_model: Option<String>,
}

/// The part of a catalog id after the last `/` (community and added models are `owner/repo`; older saved
/// records hold only the repository name).
pub fn short_id(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or(id)
}

/// Finds a model by id. An older saved id (just the repository name) matches only when exactly one model has it.
pub fn find_model<'a>(catalog: &'a [CatalogModel], id: &str) -> Option<&'a CatalogModel> {
    if let Some(m) = catalog.iter().find(|m| m.id == id) {
        return Some(m);
    }
    if id.contains('/') {
        return None;
    }
    let mut hits = catalog
        .iter()
        .filter(|m| m.id.contains('/') && short_id(&m.id) == id);
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

/// True when a saved id (`stored`, possibly an older short one) names the catalog model `model_id`.
pub fn id_matches(catalog: &[CatalogModel], stored: &str, model_id: &str) -> bool {
    stored == model_id || find_model(catalog, stored).is_some_and(|m| m.id == model_id)
}

/// One entry of Basalt's `models.json`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BasaltModel {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub max_context: u64,
    #[serde(default)]
    pub input: Vec<String>,
    #[serde(default)]
    pub pack: Option<String>,
    #[serde(default)]
    pub guide: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BasaltModelList {
    models: Vec<BasaltModel>,
}

/// One Onyx pick.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnyxPick {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub maker: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub recommended_for_vram_gib: Option<u32>,
    /// Known packs (used until a Hugging Face listing is available). A missing `sha256` means "look it up first".
    #[serde(default)]
    pub packs: Vec<PickPack>,
}

/// Extra facts about one model that Basalt's `models.json` does not carry.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOverride {
    /// The model can think before answering (Reasoning).
    #[serde(default)]
    pub reasoning: bool,
    /// The model can call tools (Tools).
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub base_model: Option<String>,
}

/// The overrides file (`catalog-overrides.json`), keyed by model id.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Overrides {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub models: BTreeMap<String, ModelOverride>,
}

impl Overrides {
    /// The embedded overrides.
    pub fn embedded() -> Overrides {
        serde_json::from_str(EMBEDDED_OVERRIDES).unwrap_or_default()
    }
}

/// A pack named in the Onyx picks file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickPack {
    pub file: String,
    pub total_size: u64,
    #[serde(default)]
    pub quant: String,
    #[serde(default)]
    pub sha256: String,
}

/// Friendly details for a community repository.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub maker: String,
    #[serde(default)]
    pub description: String,
}

/// The Onyx catalog file (`catalog.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnyxCatalog {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub picks: Vec<OnyxPick>,
    #[serde(default)]
    pub community: BTreeMap<String, CommunityInfo>,
}

/// A file in a Hugging Face repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfFile {
    pub path: String,
    pub size: u64,
    /// SHA-256 from the LFS record.
    pub sha256: Option<String>,
}

/// Which sources are shown. CivitAI is not a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Sources {
    pub onyx_picks: bool,
    pub basalt_official: bool,
    pub community: bool,
    pub added_by_me: bool,
}

impl Default for Sources {
    fn default() -> Self {
        Sources {
            onyx_picks: true,
            basalt_official: true,
            community: true,
            added_by_me: true,
        }
    }
}

/// A model the user added by pasting a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedModel {
    pub repo: String,
    pub packs: Vec<Pack>,
}

/// What a pasted link turned out to be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkInspection {
    pub repo: String,
    pub packs: Vec<Pack>,
    pub gguf_only: bool,
    pub message: String,
}

/// P37: one repository found by "Search Hugging Face": a repository that holds `.basalt` files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfSearchResult {
    /// The catalog id the model gets once it is in the list (`owner/repo` for community uploads).
    pub model_id: String,
    pub repo: String,
    pub uploader: String,
    pub downloads: Option<u64>,
    pub likes: Option<u64>,
    pub last_modified: Option<String>,
    pub packs: Vec<Pack>,
    /// True when it is not one of Basalt's own or an Onyx pick: "Community upload · not checked by Onyx Studio".
    pub community: bool,
}

/// How many repositories a search looks into (each costs one file listing).
pub const SEARCH_LOOKUPS: usize = 20;

// ---------- pure helpers ----------

/// Maps Basalt's `input` list and context size to abilities. Text is always there.
pub fn abilities_for(input: &[String], max_context: u64) -> Vec<Ability> {
    let mut a = vec![Ability::Text];
    if input.iter().any(|i| i == "image") {
        a.push(Ability::Pictures);
    }
    if input.iter().any(|i| i == "video") {
        a.push(Ability::Video);
    }
    if max_context >= 262_144 {
        a.push(Ability::LongDocuments);
    }
    a
}

/// Maps Hugging Face's own labels (the `pipeline_tag` and the repository `tags`) to abilities, for models that
/// have no entry in the overrides file (community and added models). Text is always there.
pub fn abilities_from_hf(pipeline_tag: Option<&str>, tags: &[String]) -> Vec<Ability> {
    let lower: Vec<String> = tags.iter().map(|t| t.to_ascii_lowercase()).collect();
    let has = |names: &[&str]| lower.iter().any(|t| names.contains(&t.as_str()));
    let task = pipeline_tag.unwrap_or("").to_ascii_lowercase();
    let mut a = vec![Ability::Text];
    if matches!(task.as_str(), "image-text-to-text" | "any-to-any")
        || has(&["vision", "multimodal", "image-text-to-text"])
    {
        a.push(Ability::Pictures);
    }
    if matches!(task.as_str(), "video-text-to-text" | "any-to-any")
        || has(&["video", "video-text-to-text"])
    {
        a.push(Ability::Video);
    }
    if has(&["long-context", "long_context"]) {
        a.push(Ability::LongDocuments);
    }
    if has(&["reasoning", "thinking", "chain-of-thought"]) {
        a.push(Ability::Reasoning);
    }
    if has(&["tool-use", "tools", "function-calling", "tool-calling"]) {
        a.push(Ability::Tools);
    }
    a
}

/// A repository named in a link, and the file if the link pointed at one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HfLink {
    pub repo: String,
    pub file: Option<String>,
}

fn valid_segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Parses `https://huggingface.co/<owner>/<repo>` and `.../blob|resolve|tree/<rev>/<file>` links.
pub fn parse_hf_link(url: &str) -> Option<HfLink> {
    let url = url.trim();
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    if !matches!(
        host.to_ascii_lowercase().as_str(),
        "huggingface.co" | "www.huggingface.co" | "hf.co"
    ) {
        return None;
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segs.len() < 2
        || matches!(
            segs[0],
            "datasets" | "spaces" | "docs" | "api" | "blog" | "papers" | "collections"
        )
    {
        return None;
    }
    if !valid_segment(segs[0]) || !valid_segment(segs[1]) {
        return None;
    }
    let repo = format!("{}/{}", segs[0], segs[1]);
    let file = match segs.get(2) {
        Some(&"blob") | Some(&"resolve") if segs.len() > 4 => Some(segs[4..].join("/")),
        _ => None,
    };
    Some(HfLink { repo, file })
}

/// Splits `NAME-01.basalt` into (`NAME`, 1).
pub fn split_part_name(file_name: &str) -> Option<(String, u32)> {
    let re = Regex::new(r"^(.*)-(\d{2})\.basalt$").ok()?;
    let c = re.captures(file_name)?;
    Some((c[1].to_string(), c[2].parse().ok()?))
}

fn is_basalt_file(f: &HfFile) -> bool {
    f.path.to_ascii_lowercase().ends_with(".basalt")
}

/// Keeps only the `.basalt` files of a listing.
pub fn basalt_files(files: &[HfFile]) -> Vec<HfFile> {
    files
        .iter()
        .filter(|f| is_basalt_file(f))
        .cloned()
        .collect()
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Removes a model id from the start of a file stem, ignoring case and punctuation. Returns the rest.
fn strip_model_prefix(stem: &str, id: &str) -> Option<String> {
    let want = norm(id);
    let mut got = String::new();
    let mut end = 0;
    for (i, c) in stem.char_indices() {
        if got == want {
            break;
        }
        if c.is_ascii_alphanumeric() {
            got.push(c.to_ascii_lowercase());
            if !want.starts_with(&got) {
                return None;
            }
        }
        end = i + c.len_utf8();
    }
    if got != want {
        return None;
    }
    Some(stem[end..].trim_matches(['-', '_', ' ']).to_string())
}

fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Groups `.basalt` files into packs: numbered parts become one pack, other files one pack each.
pub fn group_packs(files: &[HfFile]) -> Vec<Pack> {
    let mut groups: BTreeMap<String, Vec<(u32, &HfFile)>> = BTreeMap::new();
    for f in files.iter().filter(|f| is_basalt_file(f)) {
        let base = base_name(&f.path);
        let dir = &f.path[..f.path.len() - base.len()];
        let (key, n) = match split_part_name(base) {
            Some((stem, n)) => (format!("{dir}{stem}"), n),
            None => (format!("{dir}{}", base.trim_end_matches(".basalt")), 0),
        };
        groups.entry(key).or_default().push((n, f));
    }
    groups
        .into_iter()
        .map(|(key, mut parts)| {
            parts.sort_by_key(|(n, _)| *n);
            let parts: Vec<PackFile> = parts
                .into_iter()
                .map(|(_, f)| PackFile {
                    name: f.path.clone(),
                    size: f.size,
                    sha256: f.sha256.clone().unwrap_or_default().to_ascii_lowercase(),
                })
                .collect();
            let total_size = parts.iter().map(|p| p.size).sum();
            let stem = base_name(&key).to_string();
            Pack {
                file: parts[0].name.clone(),
                total_size,
                quant: quant_from_stem(&stem),
                parts,
            }
        })
        .collect()
}

fn quant_from_stem(stem: &str) -> String {
    // The quantisation is the last dash-separated word of the name, for example `NVFP4`.
    stem.rsplit(['-', '_'])
        .next()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
}

/// The packs of a shared repository that belong to `model_id`, with `quant` read from the file name.
pub fn packs_for_model(model_id: &str, repo_packs: &[Pack], models_in_repo: usize) -> Vec<Pack> {
    let mut out = Vec::new();
    for p in repo_packs {
        let stem = base_name(&p.file).trim_end_matches(".basalt");
        let stem = match split_part_name(base_name(&p.file)) {
            Some((s, _)) => s,
            None => stem.to_string(),
        };
        match strip_model_prefix(&stem, model_id) {
            Some(rest) => {
                let mut p = p.clone();
                if !rest.is_empty() {
                    p.quant = rest;
                }
                out.push(p);
            }
            None if models_in_repo <= 1 => out.push(p.clone()),
            None => {}
        }
    }
    out
}

fn repo_of_pack_url(url: &str) -> Option<String> {
    parse_hf_link(url).map(|l| l.repo)
}

fn guess_maker(id: &str) -> String {
    let lower = id.to_ascii_lowercase();
    let table = [
        ("qwen", "Alibaba Qwen"),
        ("gemma", "Google"),
        ("deepseek", "DeepSeek"),
        ("glm", "Zhipu AI"),
        ("ernie", "Baidu"),
        ("hy", "Tencent"),
        ("inkling", "Inkling"),
    ];
    table
        .iter()
        .find(|(p, _)| lower.starts_with(p))
        .map(|(_, m)| m.to_string())
        .unwrap_or_default()
}

/// Everything the merge needs.
#[derive(Debug, Default)]
pub struct BuildInput {
    pub basalt: Vec<BasaltModel>,
    pub onyx: OnyxCatalog,
    /// Repo → its `.basalt` files.
    pub listings: HashMap<String, Vec<HfFile>>,
    pub community_repos: Vec<String>,
    pub added: Vec<AddedModel>,
    pub sources: Sources,
    /// Extra facts per model id (reasoning, tools, task, base model).
    pub overrides: Overrides,
    /// Downloads and last change per repository (from Hugging Face lists; may be partial).
    pub stats: HashMap<String, RepoStats>,
}

/// Merges all sources. Onyx picks override Basalt's name and description.
pub fn build_catalog(input: &BuildInput) -> Vec<CatalogModel> {
    let mut models: Vec<CatalogModel> = Vec::new();

    let mut repo_counts: HashMap<String, usize> = HashMap::new();
    for m in &input.basalt {
        if let Some(r) = m.pack.as_deref().and_then(repo_of_pack_url) {
            *repo_counts.entry(r).or_default() += 1;
        }
    }

    for b in &input.basalt {
        let repo = b
            .pack
            .as_deref()
            .and_then(repo_of_pack_url)
            .unwrap_or_default();
        let pick = if input.sources.onyx_picks {
            input.onyx.picks.iter().find(|p| p.id == b.id)
        } else {
            None
        };
        if !input.sources.basalt_official && pick.is_none() {
            continue;
        }
        let mut packs = match input.listings.get(&repo) {
            Some(files) => packs_for_model(
                &b.id,
                &group_packs(files),
                repo_counts.get(&repo).copied().unwrap_or(1),
            ),
            None => Vec::new(),
        };
        if packs.is_empty() {
            if let Some(p) = pick {
                packs = p.packs.iter().map(pick_pack_to_pack).collect();
            }
        }
        let mut m = CatalogModel {
            id: b.id.clone(),
            name: b.name.clone(),
            maker: guess_maker(&b.id),
            description: String::new(),
            source: Source::BasaltOfficial,
            repo: repo.clone(),
            abilities: abilities_for(&b.input, b.max_context),
            max_context: b.max_context,
            kind: if b.kind == "dense" {
                ModelKind::Dense
            } else {
                ModelKind::Moe
            },
            packs,
            recommended_for_vram_gib: None,
            guide_url: b.guide.as_ref().map(|g| format!("{GUIDE_BASE}{g}")),
            task: None,
            base_model: None,
            downloads: stat_of(&input.stats, &repo).and_then(|s| s.downloads),
            updated: stat_of(&input.stats, &repo).and_then(|s| s.updated.clone()),
            uploads: Vec::new(),
            family: None,
        };
        if let Some(o) = input.overrides.models.get(&b.id) {
            if o.reasoning {
                m.abilities.push(Ability::Reasoning);
            }
            if o.tools {
                m.abilities.push(Ability::Tools);
            }
            m.task = o.task.clone();
            m.base_model = o.base_model.clone();
        }
        if let Some(p) = pick {
            m.source = Source::OnyxPick;
            m.name = p.name.clone();
            if !p.maker.is_empty() {
                m.maker = p.maker.clone();
            }
            m.description = p.description.clone();
            m.recommended_for_vram_gib = p.recommended_for_vram_gib;
        }
        models.push(m);
    }

    if input.sources.community {
        // Hugging Face names are not case-sensitive, so the same repository spelled two ways is one repository.
        let known: Vec<String> = models.iter().map(|m| m.repo.to_ascii_lowercase()).collect();
        // (repo, packs) in order, then grouped by their files: copies of one upload by other people are one row.
        let mut seen: Vec<&String> = Vec::new();
        type Member<'a> = (&'a String, Vec<Pack>);
        let mut groups: Vec<(Option<String>, Vec<Member>)> = Vec::new();
        for repo in &input.community_repos {
            if known.contains(&repo.to_ascii_lowercase())
                || seen.iter().any(|r| r.eq_ignore_ascii_case(repo))
            {
                continue;
            }
            let Some(files) = input.listings.get(repo) else {
                continue;
            };
            let packs = group_packs(files);
            if packs.is_empty() {
                continue;
            }
            seen.push(repo);
            let sig = files_signature(&packs);
            match sig
                .as_ref()
                .and_then(|s| groups.iter_mut().find(|(g, _)| g.as_ref() == Some(s)))
            {
                Some((_, members)) => members.push((repo, packs)),
                None => groups.push((sig, vec![(repo, packs)])),
            }
        }
        let mut extra: Vec<CatalogModel> = Vec::new();
        for (_, mut members) in groups {
            // The upload with the most downloads is the one shown, then the rest by downloads (ties keep the search order).
            let dl = |r: &String| stat_of(&input.stats, r).and_then(|s| s.downloads).unwrap_or(0);
            members.sort_by_key(|(r, _)| std::cmp::Reverse(dl(r)));
            let uploads: Vec<Upload> = if members.len() > 1 {
                members
                    .iter()
                    .map(|(r, _)| Upload {
                        repo: (*r).clone(),
                        uploader: r.split('/').next().unwrap_or("").to_string(),
                        downloads: stat_of(&input.stats, r).and_then(|s| s.downloads),
                        updated: stat_of(&input.stats, r).and_then(|s| s.updated.clone()),
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let (repo, packs) = members.swap_remove(0);
            let info = input.onyx.community.get(repo).cloned().unwrap_or_default();
            let mut m = simple_model(repo, packs, Source::Community, Some(info));
            m.downloads = stat_of(&input.stats, repo).and_then(|s| s.downloads);
            m.updated = stat_of(&input.stats, repo).and_then(|s| s.updated.clone());
            m.uploads = uploads;
            extra.push(m);
        }
        distinguish_names(&mut extra);
        assign_families(&models, &mut extra, &input.stats);
        models.extend(extra);
    }

    if input.sources.added_by_me {
        for a in &input.added {
            if models
                .iter()
                .any(|m| m.repo == a.repo && m.source == Source::AddedByMe)
            {
                continue;
            }
            models.push(simple_model(
                &a.repo,
                a.packs.clone(),
                Source::AddedByMe,
                None,
            ));
        }
    }
    models
}

/// Letters and digits only, lower case: "Qwen4 35B A3B" and "Qwen4-35B-A3B" read the same.
fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// For a mixture-of-experts model such as "Qwen4-35B-A3B": its squashed name without the trailing active-size
/// part ("qwen435b") and its size class ("35b"). None for other names (there is nothing careful to match on).
fn moe_prefix(id: &str) -> Option<(String, String)> {
    let short = short_id(id);
    let tokens: Vec<String> = short.split(|c: char| !c.is_ascii_alphanumeric() && c != '.').filter(|t| !t.is_empty()).map(|t| t.to_ascii_lowercase()).collect();
    let is_size = |t: &str, active: bool| {
        let t = t.strip_suffix('b').unwrap_or("");
        let t = if active { t.strip_prefix('a').unwrap_or("") } else { t };
        !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.') && t.chars().next().is_some_and(|c| c.is_ascii_digit())
    };
    let last = tokens.last()?;
    if !is_size(last, true) {
        return None;
    }
    let size = tokens[..tokens.len() - 1].iter().rev().find(|t| is_size(t, false))?;
    let all = squash(short);
    let prefix = all[..all.len() - squash(last).len()].to_string();
    (prefix.len() >= 6).then(|| (prefix, squash(size)))
}

/// Finds which model each community version is a version of: the original named in Hugging Face's `base_model`
/// (followed through versions of versions), matched to an official model by its original or repository, else by
/// the official model's name inside the version's name; versions of an original that isn't in the list share it.
fn assign_families(
    known: &[CatalogModel],
    community: &mut [CatalogModel],
    stats: &HashMap<String, RepoStats>,
) {
    let mut by_repo: HashMap<String, String> = HashMap::new();
    let mut by_name: Vec<(String, String)> = Vec::new();
    for k in known {
        if let Some(b) = &k.base_model {
            by_repo.insert(b.to_ascii_lowercase(), k.id.clone());
        }
        if !k.repo.is_empty() {
            by_repo.insert(k.repo.to_ascii_lowercase(), k.id.clone());
        }
        let n = squash(short_id(&k.id));
        if n.len() >= 8 {
            by_name.push((n, k.id.clone()));
        }
    }
    // Longest names first, so "Qwen3.8 Flash Next" wins over a shorter name inside it.
    by_name.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    let by_moe_prefix: Vec<(String, String, String)> = known.iter().filter_map(|k| moe_prefix(&k.id).map(|(p, size)| (p, size, k.id.clone()))).collect();
    for m in community.iter_mut() {
        let mut chain: Vec<String> = Vec::new();
        let mut at = m.repo.clone();
        for _ in 0..5 {
            match stat_of(stats, &at).and_then(|s| s.base_model.clone()) {
                Some(b) if !chain.iter().any(|c| c.eq_ignore_ascii_case(&b)) && !b.eq_ignore_ascii_case(&m.repo) => {
                    chain.push(b.clone());
                    at = b;
                }
                _ => break,
            }
        }
        let by_name_in = |text: &str| {
            let t = squash(text);
            by_name.iter().find(|(n, _)| t.contains(n.as_str())).map(|(_, id)| id.clone())
        };
        // Last resort, for an upload with no base_model tag whose name drops the "A3B" part ("Qwen4 35B NVIDIA NVFP4").
        let by_moe_in = |text: &str| {
            let t = squash(text);
            let mut hits = by_moe_prefix.iter().filter(|(p, size, _)| t.starts_with(p.as_str()) && t[p.len()..].chars().next().is_none_or(|c| !c.is_ascii_digit()) && p.ends_with(size.as_str()));
            match (hits.next(), hits.next()) {
                (Some((_, _, id)), None) => Some(id.clone()),
                _ => None,
            }
        };
        let official = chain
            .iter()
            .find_map(|b| by_repo.get(&b.to_ascii_lowercase()).cloned())
            .or_else(|| by_name_in(&m.name))
            .or_else(|| chain.iter().find_map(|b| by_name_in(short_id(b))))
            .or_else(|| by_moe_in(&m.name))
            .or_else(|| by_moe_in(short_id(&m.repo)));
        m.family = official.or_else(|| chain.last().map(|b| b.to_ascii_lowercase()));
    }
    // A version of a version whose middle step is itself in the list joins that step's model.
    for _ in 0..5 {
        let mut changed = false;
        for i in 0..community.len() {
            let Some(f) = community[i].family.clone() else { continue };
            let next = community
                .iter()
                .find(|o| o.repo.eq_ignore_ascii_case(&f) && !o.repo.eq_ignore_ascii_case(&community[i].repo))
                .and_then(|o| o.family.clone());
            if let Some(n) = next {
                if !n.eq_ignore_ascii_case(&f) {
                    community[i].family = Some(n);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

fn stat_of<'a>(stats: &'a HashMap<String, RepoStats>, repo: &str) -> Option<&'a RepoStats> {
    stats
        .get(repo)
        .or_else(|| stats.iter().find(|(k, _)| k.eq_ignore_ascii_case(repo)).map(|(_, v)| v))
}

/// What a repository's files are, by content: every pack's part sizes and SHA-256, in a fixed order.
/// None when any hash is missing (then nothing can be said to be the same).
fn files_signature(packs: &[Pack]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for p in packs {
        for f in &p.parts {
            if f.sha256.is_empty() {
                return None;
            }
            parts.push(format!("{}:{}:{}", f.name, f.size, f.sha256));
        }
    }
    parts.sort();
    Some(parts.join("|"))
}

/// Community uploads that would show under the same title get told apart: first by the repository's own name
/// (which usually carries the version, for example `-1017`), then by the uploader's name. Nothing is hidden.
fn distinguish_names(models: &mut [CatalogModel]) {
    let count = |models: &[CatalogModel], name: &str| models.iter().filter(|m| m.name == name).count();
    let dupes: Vec<String> = models
        .iter()
        .filter(|m| count(models, &m.name) > 1)
        .map(|m| m.name.clone())
        .collect();
    for m in models.iter_mut().filter(|m| dupes.contains(&m.name)) {
        let short = m.repo.split('/').next_back().unwrap_or(&m.repo);
        m.name = short
            .trim_end_matches("-Basalt")
            .trim_end_matches("-basalt")
            .replace(['-', '_'], " ");
    }
    let still: Vec<String> = models
        .iter()
        .filter(|m| count(models, &m.name) > 1)
        .map(|m| m.name.clone())
        .collect();
    for m in models.iter_mut().filter(|m| still.contains(&m.name)) {
        let owner = m.repo.split('/').next().unwrap_or("").to_string();
        m.name = format!("{} ({owner})", m.name);
    }
}

fn pick_pack_to_pack(p: &PickPack) -> Pack {
    Pack {
        file: p.file.clone(),
        total_size: p.total_size,
        quant: p.quant.clone(),
        parts: vec![PackFile {
            name: p.file.clone(),
            size: p.total_size,
            sha256: p.sha256.to_ascii_lowercase(),
        }],
    }
}

fn simple_model(
    repo: &str,
    packs: Vec<Pack>,
    source: Source,
    info: Option<CommunityInfo>,
) -> CatalogModel {
    let short = repo.split('/').next_back().unwrap_or(repo);
    let info = info.unwrap_or_default();
    let name = if info.name.is_empty() {
        short.trim_end_matches("-Basalt").replace(['-', '_'], " ")
    } else {
        info.name
    };
    CatalogModel {
        // The whole `owner/repo`: the same repository name under two uploaders must stay two different models.
        id: repo.to_string(),
        name,
        maker: if info.maker.is_empty() {
            repo.split('/').next().unwrap_or("").to_string()
        } else {
            info.maker
        },
        description: if info.description.is_empty() {
            match source {
                Source::Community => "Shared by the community. Onyx Studio can't vouch for it, but it will tell you if it fits your PC.".into(),
                _ => "A model you added from a link.".into(),
            }
        } else {
            info.description
        },
        source,
        repo: repo.to_string(),
        abilities: vec![Ability::Text],
        max_context: 0,
        kind: ModelKind::Moe,
        packs,
        recommended_for_vram_gib: None,
        guide_url: None,
        task: None,
        base_model: None,
        downloads: None,
        updated: None,
        uploads: Vec::new(),
        family: None,
    }
}

/// Builds a [`LinkInspection`] from a repository's listing.
pub fn inspect_listing(repo: &str, files: &[HfFile]) -> LinkInspection {
    let packs = group_packs(files);
    let has_gguf = files
        .iter()
        .any(|f| f.path.to_ascii_lowercase().ends_with(".gguf"));
    if packs.is_empty() && has_gguf {
        return LinkInspection {
            repo: repo.into(),
            packs,
            gguf_only: true,
            message: GGUF_MESSAGE.into(),
        };
    }
    let message = if packs.is_empty() {
        "This repository doesn't have any Basalt model files.".to_string()
    } else if packs.len() == 1 {
        "Found 1 model file you can download.".to_string()
    } else {
        format!("Found {} model files you can download.", packs.len())
    };
    LinkInspection {
        repo: repo.into(),
        packs,
        gguf_only: false,
        message,
    }
}

/// Parses a Hugging Face tree listing (`/api/models/{repo}/tree/main?recursive=true`), keeping files only.
pub fn parse_hf_tree(json: &[u8]) -> Result<Vec<HfFile>> {
    #[derive(Deserialize)]
    struct Lfs {
        oid: String,
    }
    #[derive(Deserialize)]
    struct Item {
        #[serde(rename = "type")]
        kind: String,
        path: String,
        #[serde(default)]
        size: u64,
        lfs: Option<Lfs>,
    }
    let items: Vec<Item> = serde_json::from_slice(json)?;
    Ok(items
        .into_iter()
        .filter(|i| i.kind == "file")
        .map(|i| HfFile {
            path: i.path,
            size: i.size,
            sha256: i.lfs.map(|l| l.oid),
        })
        .collect())
}

// ---------- caches on disk ----------

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogCache {
    fetched_at: u64,
    catalog: Option<OnyxCatalog>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HfCache {
    repos: HashMap<String, RepoCache>,
    community: Option<CommunityCache>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoCache {
    fetched_at: u64,
    files: Vec<HfFile>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommunityCache {
    fetched_at: u64,
    repos: Vec<String>,
    #[serde(default)]
    stats: HashMap<String, RepoStats>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn config_dir(app_dir: &Path) -> PathBuf {
    app_dir.join("config")
}

/// Reads the saved sources switches.
pub fn get_sources(app_dir: &Path) -> Result<Sources> {
    load_json(&config_dir(app_dir).join("sources.json"))
}

/// Saves the sources switches.
pub fn set_sources(app_dir: &Path, sources: &Sources) -> Result<()> {
    save_json(&config_dir(app_dir).join("sources.json"), sources)
}

/// Models added by link.
pub fn load_added(app_dir: &Path) -> Result<Vec<AddedModel>> {
    load_json(&config_dir(app_dir).join("added-models.json"))
}

/// Remembers a model added by link (replacing an earlier one from the same repository).
pub fn add_model(app_dir: &Path, added: AddedModel) -> Result<()> {
    let mut all = load_added(app_dir)?;
    all.retain(|a| a.repo != added.repo);
    all.push(added);
    save_json(&config_dir(app_dir).join("added-models.json"), &all)
}

/// How many repositories a search may leave in the list, and for how long.
pub const FOUND_MAX: usize = 50;
pub const FOUND_KEEP_SECS: u64 = 30 * 24 * 60 * 60;

/// One remembered search result. Older files hold plain repository names (no date): those count as found now.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum FoundEntry {
    Dated { repo: String, at: u64 },
    Plain(String),
}

impl FoundEntry {
    fn parts(self, now: u64) -> (String, u64) {
        match self {
            FoundEntry::Dated { repo, at } => (repo, at),
            FoundEntry::Plain(repo) => (repo, now),
        }
    }
}

fn load_found_entries(app_dir: &Path, now: u64) -> Vec<(String, u64)> {
    let raw: Vec<FoundEntry> = load_json(&config_dir(app_dir).join("found-community.json")).unwrap_or_default();
    raw.into_iter()
        .map(|e| e.parts(now))
        .filter(|(_, at)| now.saturating_sub(*at) < FOUND_KEEP_SECS)
        .take(FOUND_MAX)
        .collect()
}

/// Repositories that "Search Hugging Face" found (newest first, at most 50, kept 30 days); they stay in the list
/// as community uploads.
pub fn load_found(app_dir: &Path) -> Vec<String> {
    load_found_entries(app_dir, now_secs())
        .into_iter()
        .map(|(r, _)| r)
        .collect()
}

/// Remembers repositories a search found (at most 50, newest first, no repeats, forgotten after 30 days).
pub fn remember_found(app_dir: &Path, repos: &[String]) -> Result<()> {
    remember_found_at(app_dir, repos, now_secs())
}

fn remember_found_at(app_dir: &Path, repos: &[String], now: u64) -> Result<()> {
    let mut all: Vec<(String, u64)> = repos.iter().map(|r| (r.clone(), now)).collect();
    for (old, at) in load_found_entries(app_dir, now) {
        if !all.iter().any(|(r, _)| *r == old) {
            all.push((old, at));
        }
    }
    all.truncate(FOUND_MAX);
    let out: Vec<FoundEntry> = all
        .into_iter()
        .map(|(repo, at)| FoundEntry::Dated { repo, at })
        .collect();
    save_json(&config_dir(app_dir).join("found-community.json"), &out)
}

fn bases_file(app_dir: &Path) -> PathBuf {
    config_dir(app_dir).join("found-bases.json")
}

/// Remembers the original model of repositories found with "Search Hugging Face", so the list can fold them
/// under it (best effort; at most a few hundred entries).
fn remember_bases(app_dir: &Path, new: Vec<(String, String)>) {
    // Newest first; the oldest fall off past 400.
    let old: Vec<(String, String)> = load_json(&bases_file(app_dir)).unwrap_or_default();
    let mut all = new;
    for (r, b) in old {
        if !all.iter().any(|(x, _)| x.eq_ignore_ascii_case(&r)) {
            all.push((r, b));
        }
    }
    all.truncate(400);
    let _ = save_json(&bases_file(app_dir), &all);
}

/// Forgets a model added by link.
pub fn remove_added(app_dir: &Path, repo: &str) -> Result<()> {
    let mut all = load_added(app_dir)?;
    all.retain(|a| a.repo != repo);
    save_json(&config_dir(app_dir).join("added-models.json"), &all)
}

// ---------- network ----------

/// Reads and merges everything. Network endpoints are fields so tests can point them at a local server.
pub struct CatalogService {
    pub app_dir: PathBuf,
    /// The installed Basalt folder, if any (its `docs/models/models.json` is preferred).
    pub basalt_dir: Option<PathBuf>,
    pub hf_base: String,
    pub catalog_url: String,
    pub secrets: Arc<dyn SecretStore>,
    client: reqwest::Client,
}

impl CatalogService {
    /// A service using the real endpoints.
    pub fn new(
        app_dir: PathBuf,
        basalt_dir: Option<PathBuf>,
        secrets: Arc<dyn SecretStore>,
    ) -> Result<Self> {
        Ok(CatalogService {
            app_dir,
            basalt_dir,
            hf_base: HF_BASE.into(),
            catalog_url: CATALOG_URL.into(),
            secrets,
            client: crate::release::http_client()?,
        })
    }

    fn token(&self) -> Option<String> {
        hf_token(self.secrets.as_ref())
    }

    async fn hf_get(&self, url: &str) -> Result<reqwest::Response> {
        let mut req = self.client.get(url);
        if let Some(t) = self.token() {
            req = req.bearer_auth(t);
        }
        Ok(req.send().await?.error_for_status()?)
    }

    /// Lists the `.basalt` (and `.gguf`) files of a repository.
    pub async fn fetch_listing(&self, repo: &str) -> Result<Vec<HfFile>> {
        let url = format!(
            "{}/api/models/{repo}/tree/main?recursive=true",
            self.hf_base
        );
        let bytes = self.hf_get(&url).await?.bytes().await?;
        parse_hf_tree(&bytes)
    }

    /// Searches Hugging Face for repositories that mention Basalt.
    pub async fn search_community(&self) -> Result<Vec<(String, RepoStats)>> {
        let url = format!(
            "{}/api/models?search=Basalt&limit=100&sort=downloads&direction=-1",
            self.hf_base
        );
        let bytes = self.hf_get(&url).await?.bytes().await?;
        let hits = crate::hf::parse_search_results(&bytes)?;
        Ok(hits
            .into_iter()
            .map(|h| {
                (
                    h.repo,
                    RepoStats {
                        downloads: h.downloads,
                        updated: h.last_modified,
                        base_model: h.base_model,
                    },
                )
            })
            .collect())
    }

    /// P37: searches Hugging Face for repositories that hold `.basalt` files (Hub search, then each hit's file
    /// listing; only repositories with at least one Basalt pack are returned). Results are remembered, so they
    /// can be downloaded from the Models list like any other model.
    pub async fn search_hf(&self, query: &str) -> Result<Vec<HfSearchResult>> {
        let query = query.trim();
        if query.chars().count() > 100 || query.chars().any(|c| c.is_control()) {
            return Err(OnyxError::Invalid("That search is too long.".into()));
        }
        // "Basalt" is always part of the search: that is how model makers name Basalt packs.
        let terms = if query.to_ascii_lowercase().contains("basalt") {
            query.to_string()
        } else {
            format!("{query} basalt").trim().to_string()
        };
        let url = reqwest::Url::parse_with_params(
            &format!("{}/api/models", self.hf_base),
            &[
                ("search", terms.as_str()),
                ("limit", "40"),
                ("sort", "downloads"),
                ("direction", "-1"),
            ],
        )
        .map_err(|_| OnyxError::Invalid("That search can't be used.".into()))?;
        let bytes = self.hf_get(url.as_str()).await?.bytes().await?;
        let hits = crate::hf::parse_search_results(&bytes)?;

        let official: Vec<String> = self
            .basalt_models()
            .iter()
            .filter_map(|m| m.pack.as_deref().and_then(repo_of_pack_url))
            .collect();
        let cache_path = config_dir(&self.app_dir).join("hf-cache.json");
        let mut cache: HfCache = load_json(&cache_path).unwrap_or_default();
        let mut out = Vec::new();
        let mut bases: Vec<(String, String)> = Vec::new();
        for hit in hits.into_iter().take(SEARCH_LOOKUPS) {
            if let Some(b) = &hit.base_model {
                bases.push((hit.repo.clone(), b.clone()));
            }
            let Some(files) = self.listing_cached(&mut cache, &hit.repo).await else {
                continue;
            };
            let packs = group_packs(&basalt_files(&files));
            if packs.is_empty() {
                continue;
            }
            out.push(HfSearchResult {
                model_id: if official.contains(&hit.repo) {
                    hit.repo.rsplit('/').next().unwrap_or(&hit.repo).to_string()
                } else {
                    hit.repo.clone()
                },
                community: !official.contains(&hit.repo),
                repo: hit.repo,
                uploader: hit.uploader,
                downloads: hit.downloads,
                likes: hit.likes,
                last_modified: hit.last_modified,
                packs,
            });
        }
        let _ = save_json(&cache_path, &cache);
        let found: Vec<String> = out
            .iter()
            .filter(|r| r.community)
            .map(|r| r.repo.clone())
            .collect();
        if !found.is_empty() {
            remember_found(&self.app_dir, &found)?;
        }
        if !bases.is_empty() {
            remember_bases(&self.app_dir, bases);
        }
        Ok(out)
    }

    /// The Basalt model list: the installed copy, else the embedded one.
    pub fn basalt_models(&self) -> Vec<BasaltModel> {
        let installed = self
            .basalt_dir
            .as_ref()
            .and_then(|d| std::fs::read(d.join("docs").join("models").join("models.json")).ok())
            .and_then(|b| serde_json::from_slice::<BasaltModelList>(&b).ok());
        installed
            .or_else(|| serde_json::from_str::<BasaltModelList>(EMBEDDED_BASALT_MODELS).ok())
            .map(|l| l.models)
            .unwrap_or_default()
    }

    /// The Onyx picks: a copy fetched within the last day, else a fresh fetch, else the embedded one.
    pub async fn onyx_catalog(&self) -> OnyxCatalog {
        let cache_path = config_dir(&self.app_dir).join("catalog-cache.json");
        let cache: CatalogCache = load_json(&cache_path).unwrap_or_default();
        if let Some(c) = &cache.catalog {
            if now_secs().saturating_sub(cache.fetched_at) < CACHE_SECS {
                return c.clone();
            }
        }
        let fetched = async {
            let resp = self
                .client
                .get(&self.catalog_url)
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?;
            let bytes = resp.bytes().await.ok()?;
            serde_json::from_slice::<OnyxCatalog>(&bytes).ok()
        }
        .await;
        if let Some(c) = fetched {
            let _ = save_json(
                &cache_path,
                &CatalogCache {
                    fetched_at: now_secs(),
                    catalog: Some(c.clone()),
                },
            );
            return c;
        }
        cache
            .catalog
            .unwrap_or_else(|| serde_json::from_str(EMBEDDED_CATALOG).unwrap_or_default())
    }

    /// Builds the whole catalog. Network trouble never fails it: stale or embedded data is used instead.
    pub async fn get_catalog(&self) -> Result<Vec<CatalogModel>> {
        let sources = get_sources(&self.app_dir)?;
        let basalt = self.basalt_models();
        let onyx = self.onyx_catalog().await;
        let added = load_added(&self.app_dir)?;

        let cache_path = config_dir(&self.app_dir).join("hf-cache.json");
        let mut cache: HfCache = load_json(&cache_path).unwrap_or_default();
        let mut listings: HashMap<String, Vec<HfFile>> = HashMap::new();

        let mut repos: Vec<String> = basalt
            .iter()
            .filter_map(|m| m.pack.as_deref().and_then(repo_of_pack_url))
            .collect();
        repos.sort();
        repos.dedup();
        for repo in repos {
            if let Some(files) = self.listing_cached(&mut cache, &repo).await {
                listings.insert(repo, basalt_files(&files));
            }
        }

        let mut community_repos = Vec::new();
        let mut stats: HashMap<String, RepoStats> = HashMap::new();
        if sources.community {
            let fresh = cache
                .community
                .as_ref()
                .filter(|c| now_secs().saturating_sub(c.fetched_at) < CACHE_SECS);
            let found = match fresh {
                Some(c) => {
                    stats.extend(c.stats.clone());
                    c.repos.clone()
                }
                None => match self.search_community().await {
                    Ok(hits) => {
                        let found: Vec<String> = hits.iter().map(|(r, _)| r.clone()).collect();
                        let hit_stats: HashMap<String, RepoStats> = hits.into_iter().collect();
                        stats.extend(hit_stats.clone());
                        cache.community = Some(CommunityCache {
                            fetched_at: now_secs(),
                            repos: found.clone(),
                            stats: hit_stats,
                        });
                        found
                    }
                    Err(_) => match cache.community.as_ref() {
                        Some(c) => {
                            stats.extend(c.stats.clone());
                            c.repos.clone()
                        }
                        None => Vec::new(),
                    },
                },
            };
            let official: Vec<String> = basalt
                .iter()
                .filter_map(|m| m.pack.as_deref().and_then(repo_of_pack_url))
                .collect();
            for repo in found.into_iter().chain(onyx.community.keys().cloned()) {
                if official.contains(&repo) || community_repos.contains(&repo) {
                    continue;
                }
                if let Some(files) = self.listing_cached(&mut cache, &repo).await {
                    let b = basalt_files(&files);
                    if !b.is_empty() {
                        listings.insert(repo.clone(), b);
                        community_repos.push(repo);
                    }
                }
            }
        }
        // P37: repositories the person found with "Search Hugging Face" stay in the list as community uploads,
        // even when the Community source is switched off (they asked for them by name).
        let mut sources = sources;
        let official: Vec<String> = basalt
            .iter()
            .filter_map(|m| m.pack.as_deref().and_then(repo_of_pack_url))
            .collect();
        for repo in load_found(&self.app_dir) {
            if official.contains(&repo) || community_repos.contains(&repo) {
                continue;
            }
            if let Some(files) = self.listing_cached(&mut cache, &repo).await {
                let b = basalt_files(&files);
                if !b.is_empty() {
                    listings.insert(repo.clone(), b);
                    community_repos.push(repo);
                    sources.community = true;
                }
            }
        }
        let _ = save_json(&cache_path, &cache);
        // Official repositories and found ones that the list did not return: use the facts the model page saved.
        for repo in listings.keys() {
            if !stats.contains_key(repo) {
                if let Some(s) = crate::hf::cached_stats(&self.app_dir, repo) {
                    stats.insert(repo.clone(), s);
                }
            }
        }
        let found_bases: Vec<(String, String)> = load_json(&bases_file(&self.app_dir)).unwrap_or_default();
        for (repo, base) in found_bases {
            // The stats key as already spelled, when there is one (Hugging Face names ignore case).
            let key = stats.keys().find(|k| k.eq_ignore_ascii_case(&repo)).cloned().unwrap_or(repo);
            let s = stats.entry(key).or_default();
            if s.base_model.is_none() {
                s.base_model = Some(base);
            }
        }

        Ok(build_catalog(&BuildInput {
            basalt,
            onyx,
            listings,
            community_repos,
            added,
            sources,
            overrides: Overrides::embedded(),
            stats,
        }))
    }

    async fn listing_cached(&self, cache: &mut HfCache, repo: &str) -> Option<Vec<HfFile>> {
        if let Some(c) = cache.repos.get(repo) {
            if now_secs().saturating_sub(c.fetched_at) < CACHE_SECS {
                return Some(c.files.clone());
            }
        }
        match self.fetch_listing(repo).await {
            Ok(files) => {
                cache.repos.insert(
                    repo.to_string(),
                    RepoCache {
                        fetched_at: now_secs(),
                        files: files.clone(),
                    },
                );
                Some(files)
            }
            Err(_) => cache.repos.get(repo).map(|c| c.files.clone()),
        }
    }

    /// Looks at a pasted link and says what is behind it.
    pub async fn inspect_link(&self, url: &str) -> Result<LinkInspection> {
        let Some(link) = parse_hf_link(url) else {
            return Ok(LinkInspection {
                repo: String::new(),
                packs: Vec::new(),
                gguf_only: false,
                message: NOT_HF_MESSAGE.into(),
            });
        };
        let files = match self.fetch_listing(&link.repo).await {
            Ok(f) => f,
            Err(OnyxError::Network(m)) if m.contains("404") || m.contains("401") || m.contains("403") => {
                return Ok(LinkInspection {
                    repo: link.repo,
                    packs: Vec::new(),
                    gguf_only: false,
                    message: "We couldn't open that model. It may be private or the link may have a typo.".into(),
                })
            }
            Err(e) => return Err(e),
        };
        Ok(inspect_listing(&link.repo, &files))
    }

    /// Checks a Hugging Face token with `whoami-v2`, then saves it to the secure store.
    pub async fn set_hf_token(&self, token: &str) -> Result<()> {
        let token = token.trim();
        if token.is_empty() {
            return Err(OnyxError::Invalid(
                "Paste your Hugging Face token first.".into(),
            ));
        }
        let resp = self
            .client
            .get(format!("{}/api/whoami-v2", self.hf_base))
            .bearer_auth(token)
            .send()
            .await?;
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(OnyxError::Invalid(
                "Hugging Face didn't accept that token. Check that you copied all of it.".into(),
            ));
        }
        resp.error_for_status()?;
        self.secrets.set(crate::secrets::HF_ACCOUNT, token)
    }

    /// Removes the saved Hugging Face token.
    pub fn clear_hf_token(&self) -> Result<()> {
        self.secrets.delete(crate::secrets::HF_ACCOUNT)
    }

    /// Whether a token is saved.
    pub fn has_hf_token(&self) -> bool {
        self.token().is_some()
    }
}

#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;
    /// A community model for tests in other modules.
    pub fn community(repo: &str) -> CatalogModel {
        simple_model(repo, Vec::new(), Source::Community, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryStore;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TREE: &str = include_str!("../tests/fixtures/hf-tree-qwen4.json");

    fn tree() -> Vec<HfFile> {
        parse_hf_tree(TREE.as_bytes()).unwrap()
    }

    #[test]
    fn parses_the_tree_and_keeps_lfs_hashes() {
        let files = tree();
        assert!(files.iter().all(|f| f.path != "docs"));
        let nv = files
            .iter()
            .find(|f| f.path == "Qwen4-35B-A3B-NVFP4.basalt")
            .unwrap();
        assert_eq!(nv.size, 34_384_266_513);
        assert_eq!(nv.sha256.as_deref().map(str::len), Some(64));
        assert_eq!(basalt_files(&files).len(), 3);
    }

    #[test]
    fn groups_numbered_parts_into_one_pack() {
        let packs = group_packs(&tree());
        assert_eq!(packs.len(), 2);
        let mx = packs.iter().find(|p| p.quant == "MXFP8").unwrap();
        assert_eq!(mx.file, "Qwen4-35B-A3B-MXFP8-01.basalt");
        assert_eq!(mx.parts.len(), 2);
        assert_eq!(mx.total_size, 21_474_836_480 + 15_032_385_536);
        let nv = packs.iter().find(|p| p.quant == "NVFP4").unwrap();
        assert_eq!(nv.parts.len(), 1);
        assert_eq!(nv.total_size, 34_384_266_513);
    }

    #[test]
    fn split_part_names() {
        assert_eq!(
            split_part_name("Big-Model-03.basalt"),
            Some(("Big-Model".into(), 3))
        );
        assert_eq!(split_part_name("Model-NVFP4.basalt"), None);
        assert_eq!(split_part_name("Model-1.basalt"), None);
    }

    #[test]
    fn parses_hugging_face_links() {
        let l = parse_hf_link("https://huggingface.co/jesdga/Qwen4-35B-A3B-Basalt").unwrap();
        assert_eq!(
            l,
            HfLink {
                repo: "jesdga/Qwen4-35B-A3B-Basalt".into(),
                file: None
            }
        );
        let l = parse_hf_link("https://huggingface.co/jesdga/Qwen4-35B-A3B-Basalt/blob/main/Qwen4-35B-A3B-NVFP4.basalt?download=true").unwrap();
        assert_eq!(l.file.as_deref(), Some("Qwen4-35B-A3B-NVFP4.basalt"));
        let l = parse_hf_link(" https://huggingface.co/a/b/resolve/abc123/dir/x.basalt ").unwrap();
        assert_eq!(
            (l.repo.as_str(), l.file.as_deref()),
            ("a/b", Some("dir/x.basalt"))
        );
        assert_eq!(
            parse_hf_link("https://huggingface.co/a/b/tree/main")
                .unwrap()
                .file,
            None
        );
        assert!(parse_hf_link("https://example.com/a/b").is_none());
        assert!(parse_hf_link("https://huggingface.co/datasets/a/b").is_none());
        assert!(parse_hf_link("https://huggingface.co/onlyone").is_none());
        assert!(parse_hf_link("not a link").is_none());
        assert!(parse_hf_link("https://huggingface.co/a b/c").is_none());
    }

    #[test]
    fn maps_abilities() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(abilities_for(&s(&["text"]), 8192), vec![Ability::Text]);
        assert_eq!(
            abilities_for(&s(&["text", "image"]), 8192),
            vec![Ability::Text, Ability::Pictures]
        );
        assert_eq!(
            abilities_for(&s(&["text", "image", "video"]), 262_144),
            vec![
                Ability::Text,
                Ability::Pictures,
                Ability::Video,
                Ability::LongDocuments
            ]
        );
        assert!(!abilities_for(&s(&["text"]), 262_143).contains(&Ability::LongDocuments));
    }

    #[test]
    fn p28_hugging_face_tags_map_to_the_chips() {
        let t = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            abilities_from_hf(Some("text-generation"), &t(&[])),
            vec![Ability::Text]
        );
        assert_eq!(
            abilities_from_hf(
                Some("image-text-to-text"),
                &t(&["Reasoning", "tool-use", "long-context"])
            ),
            vec![
                Ability::Text,
                Ability::Pictures,
                Ability::LongDocuments,
                Ability::Reasoning,
                Ability::Tools
            ]
        );
        assert!(abilities_from_hf(Some("video-text-to-text"), &t(&[])).contains(&Ability::Video));
        assert!(abilities_from_hf(None, &t(&["function-calling"])).contains(&Ability::Tools));
        assert!(!abilities_from_hf(None, &t(&["unrelated"])).contains(&Ability::Pictures));
    }

    #[test]
    fn p28_the_overrides_add_reasoning_tools_task_and_base_for_the_current_catalog() {
        let o = Overrides::embedded();
        // Every model in Basalt's list has an entry, so no chip is silently missing.
        for m in basalt_list() {
            assert!(o.models.contains_key(&m.id), "{} has no override", m.id);
        }
        let cat = build_catalog(&BuildInput {
            basalt: basalt_list(),
            overrides: o,
            ..Default::default()
        });
        let q = cat.iter().find(|m| m.id == "Qwen4-35B-A3B").unwrap();
        assert!(q.abilities.contains(&Ability::Reasoning) && q.abilities.contains(&Ability::Tools));
        assert_eq!(q.task.as_deref(), Some("Image-Text-to-Text"));
        assert_eq!(q.base_model.as_deref(), Some("Qwen/Qwen4-35B-A3B"));
        let json = serde_json::to_value(q).unwrap();
        assert!(json["abilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "reasoning"));
    }

    fn basalt_list() -> Vec<BasaltModel> {
        serde_json::from_str::<BasaltModelList>(EMBEDDED_BASALT_MODELS)
            .unwrap()
            .models
    }

    #[test]
    fn embedded_files_parse() {
        assert!(basalt_list().len() >= 10);
        let onyx: OnyxCatalog = serde_json::from_str(EMBEDDED_CATALOG).unwrap();
        assert!(onyx
            .picks
            .iter()
            .any(|p| p.id == "Qwen4-35B-A3B" && p.recommended_for_vram_gib == Some(16)));
    }

    #[test]
    fn onyx_pick_overrides_basalt_name_and_description() {
        let onyx: OnyxCatalog = serde_json::from_str(EMBEDDED_CATALOG).unwrap();
        let mut listings = HashMap::new();
        listings.insert(
            "jesdga/Qwen4-35B-A3B-Basalt".to_string(),
            basalt_files(&tree()),
        );
        let cat = build_catalog(&BuildInput {
            basalt: basalt_list(),
            onyx,
            listings,
            ..Default::default()
        });
        let q = cat.iter().find(|m| m.id == "Qwen4-35B-A3B").unwrap();
        assert_eq!(q.source, Source::OnyxPick);
        assert_eq!(q.name, "Qwen4 (35B)");
        assert!(q.description.contains("16 GB"));
        assert_eq!(q.recommended_for_vram_gib, Some(16));
        assert_eq!(q.packs.len(), 2);
        assert!(
            q.abilities.contains(&Ability::Video) && q.abilities.contains(&Ability::LongDocuments)
        );
        let g = cat.iter().find(|m| m.id == "Gemma-4-12B").unwrap();
        assert_eq!(g.source, Source::OnyxPick);
        let ernie = cat.iter().find(|m| m.id == "ERNIE-5.5-Flash").unwrap();
        assert_eq!(ernie.source, Source::BasaltOfficial);
        assert_eq!(ernie.abilities, vec![Ability::Text, Ability::LongDocuments]);
        assert_eq!(ernie.maker, "Baidu");
    }

    #[test]
    fn embedded_pick_packs_are_used_without_a_listing() {
        let onyx: OnyxCatalog = serde_json::from_str(EMBEDDED_CATALOG).unwrap();
        let cat = build_catalog(&BuildInput {
            basalt: basalt_list(),
            onyx,
            ..Default::default()
        });
        let q = cat.iter().find(|m| m.id == "Qwen4-35B-A3B").unwrap();
        assert_eq!(q.packs[0].total_size, 34_384_266_513);
        assert_eq!(q.packs[0].parts[0].sha256, "");
    }

    #[test]
    fn shared_repo_packs_go_to_the_matching_model() {
        let files = vec![
            HfFile {
                path: "Gemma-4-12B-FP8.basalt".into(),
                size: 14_400_000_000,
                sha256: Some("a".repeat(64)),
            },
            HfFile {
                path: "Gemma-4-31B-FP8.basalt".into(),
                size: 33_000_000_000,
                sha256: Some("b".repeat(64)),
            },
        ];
        let mut listings = HashMap::new();
        listings.insert("jesdga/Gemma-4-Basalt".to_string(), files);
        let cat = build_catalog(&BuildInput {
            basalt: basalt_list(),
            listings,
            ..Default::default()
        });
        let g12 = cat.iter().find(|m| m.id == "Gemma-4-12B").unwrap();
        assert_eq!(g12.packs.len(), 1);
        assert_eq!(g12.packs[0].file, "Gemma-4-12B-FP8.basalt");
        assert_eq!(g12.packs[0].quant, "FP8");
        let g26 = cat.iter().find(|m| m.id == "Gemma-4-26B-A4B").unwrap();
        assert!(g26.packs.is_empty());
    }

    #[test]
    fn sources_can_be_switched_off() {
        let onyx: OnyxCatalog = serde_json::from_str(EMBEDDED_CATALOG).unwrap();
        let sources = Sources {
            basalt_official: false,
            ..Sources::default()
        };
        let cat = build_catalog(&BuildInput {
            basalt: basalt_list(),
            onyx,
            sources,
            ..Default::default()
        });
        assert!(cat.iter().all(|m| m.source == Source::OnyxPick));
        let sources = Sources {
            onyx_picks: false,
            ..Sources::default()
        };
        let cat = build_catalog(&BuildInput {
            basalt: basalt_list(),
            sources,
            ..Default::default()
        });
        assert!(cat.iter().all(|m| m.source == Source::BasaltOfficial));
    }

    #[test]
    fn community_versions_know_which_model_they_are_a_version_of() {
        let mk = |id: &str, name: &str, repo: &str, base: Option<&str>| {
            let mut m = simple_model(repo, Vec::new(), Source::Community, None);
            m.id = id.into();
            m.name = name.into();
            m.base_model = base.map(String::from);
            m
        };
        let mut official = mk("Qwen4-35B-A3B", "Qwen4 (35B)", "basalt/Qwen4-35B-A3B-Basalt", Some("Qwen/Qwen4-35B-A3B"));
        official.source = Source::BasaltOfficial;
        let flash = mk("Qwen3.8-Flash-Next", "Qwen3.8 Flash-Next", "basalt/Flash-Next", None);
        let mut stats = HashMap::new();
        let st = |b: Option<&str>| RepoStats { downloads: None, updated: None, base_model: b.map(String::from) };
        stats.insert("a/Abl".to_string(), st(Some("Qwen/Qwen4-35B-A3B")));
        stats.insert("b/Abl-NVFP4".to_string(), st(Some("a/Abl")));
        stats.insert("c/Other".to_string(), st(Some("Someone/Mystery-7B")));
        stats.insert("d/Other2".to_string(), st(Some("someone/mystery-7b")));
        let mut community = vec![
            mk("a/Abl", "Abliterated thing", "a/Abl", None),
            mk("b/Abl-NVFP4", "Abl NVFP4", "b/Abl-NVFP4", None),
            mk("e/Swift", "Swift Qwen4 35B A3B Heretic", "e/Swift", None),
            mk("f/Next", "SC117 Qwen3.8 Flash Next GSQ", "f/Next", None),
            mk("c/Other", "Other", "c/Other", None),
            mk("d/Other2", "Other two", "d/Other2", None),
            mk("g/Lone", "Something else", "g/Lone", None),
        ];
        // A version of "h/Mid", which isn't in stats but is in the list and matches by name.
        stats.insert("i/Deep".to_string(), st(Some("h/Mid")));
        community.push(mk("h/Mid", "Qwen4 35B A3B Mid", "h/Mid", None));
        community.push(mk("i/Deep", "Deep", "i/Deep", None));
        assign_families(&[official, flash], &mut community, &stats);
        assert_eq!(community[7].family.as_deref(), Some("Qwen4-35B-A3B"));
        assert_eq!(community[8].family.as_deref(), Some("Qwen4-35B-A3B"));
        community.truncate(7);
        let fam: Vec<Option<&str>> = community.iter().map(|m| m.family.as_deref()).collect();
        assert_eq!(
            fam,
            vec![
                Some("Qwen4-35B-A3B"),
                Some("Qwen4-35B-A3B"),
                Some("Qwen4-35B-A3B"),
                Some("Qwen3.8-Flash-Next"),
                Some("someone/mystery-7b"),
                Some("someone/mystery-7b"),
                None
            ]
        );
    }

    #[test]
    fn untagged_uploads_fold_under_a_mixture_model_only_when_it_is_the_one_match() {
        let mk = |id: &str, name: &str, repo: &str| {
            let mut m = simple_model(repo, Vec::new(), Source::Community, None);
            m.id = id.into();
            m.name = name.into();
            m
        };
        let official = |id: &str, name: &str| {
            let mut m = mk(id, name, &format!("basalt/{id}-Basalt"));
            m.source = Source::BasaltOfficial;
            m
        };
        let known = vec![
            official("Qwen4-35B-A3B", "Qwen4 (35B)"),
            official("Qwen3.8-27B", "Qwen3.8 (27B)"),
            official("Qwen3.8-Flash-Next", "Qwen3.8 Flash-Next"),
            official("Gemma-4-12B", "Gemma 4 (12B)"),
            official("Gemma-4-26B-A4B", "Gemma 4 26B A4B"),
            official("Gemma-4-31B", "Gemma 4 (31B)"),
        ];
        let mut community = vec![
            mk("ncls-p/Qwen4-35B-NVIDIA-NVFP4", "Qwen4 35B NVIDIA NVFP4", "ncls-p/Qwen4-35B-NVIDIA-NVFP4"),
            mk("a/Q", "Qwen4 32B Thing", "a/Q"),
            mk("b/Q", "Qwen3.8 27B Heretic", "b/Q"),
            mk("c/Q", "Qwen3.8 Flash Next 27B", "c/Q"),
            mk("d/G", "Gemma 4 12B uncensored", "d/G"),
            mk("e/G", "Gemma 4 26B tuned", "e/G"),
            mk("f/G", "Gemma 4 31B tuned", "f/G"),
            mk("g/Q", "Qwen4 350B", "g/Q"),
        ];
        assign_families(&known, &mut community, &HashMap::new());
        let fam: Vec<Option<&str>> = community.iter().map(|m| m.family.as_deref()).collect();
        assert_eq!(fam[0], Some("Qwen4-35B-A3B"));
        assert_eq!(fam[1], None, "another size does not match");
        assert_eq!(fam[2], Some("Qwen3.8-27B"));
        assert_eq!(fam[3], Some("Qwen3.8-Flash-Next"));
        assert_eq!(fam[4], Some("Gemma-4-12B"));
        assert_eq!(fam[5], Some("Gemma-4-26B-A4B"), "a mixture model named with its active size is still its own match");
        assert_eq!(fam[6], Some("Gemma-4-31B"));
        assert_eq!(fam[7], None, "35 is not 350");
        // Two models with the same short name: no guess.
        let twin = vec![official("Qwen4-35B-A3B", "Qwen4 (35B)"), official("qwen4-35b-a4b", "Qwen4 35B (a4b)")];
        let mut one = vec![mk("x/Qwen4-35B-Z", "Qwen4 35B Z", "x/Qwen4-35B-Z")];
        assign_families(&twin, &mut one, &HashMap::new());
        assert_eq!(one[0].family, None);
        assert_eq!(moe_prefix("Qwen4-35B-A3B"), Some(("qwen435b".into(), "35b".into())));
        assert_eq!(moe_prefix("Gemma-4-12B"), None);
    }

    #[test]
    fn community_uploads_are_not_repeated_and_look_different_from_each_other() {
        let mut listings = HashMap::new();
        let repos = [
            "jesdga/DeepSeek-V4.1-Flash-1017-Basalt",
            "JESDGA/deepseek-v4.1-flash-1017-basalt", // the same repository, spelled another way
            "jesdga/DeepSeek-V4.1-Flash-1024-Basalt", // a different upload
            "other/DeepSeek-V4.1-Flash-1024-Basalt",  // same title, another uploader
        ];
        // Two uploads with the same title but different files stay two rows; the repeat by spelling is one repository.
        for (i, r) in repos.iter().enumerate() {
            listings.insert(r.to_string(), with_hash(basalt_files(&tree()), if i == 1 { 0 } else { i }));
        }
        let mut onyx = OnyxCatalog::default();
        for r in repos {
            onyx.community.insert(
                r.to_string(),
                CommunityInfo {
                    name: "DeepSeek V4.1 Flash".into(),
                    ..Default::default()
                },
            );
        }
        let cat = build_catalog(&BuildInput {
            onyx,
            listings,
            community_repos: repos.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        });
        assert_eq!(cat.len(), 3, "the repeat by spelling is dropped");
        let names: Vec<_> = cat.iter().map(|m| m.name.clone()).collect();
        let mut unique = names.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 3, "every row has its own title: {names:?}");
        assert!(names.iter().any(|n| n.contains("1017")));
        assert!(names.iter().any(|n| n.contains("(other)")));
    }

    /// The same files, but with another hash: a different upload.
    fn with_hash(mut files: Vec<HfFile>, n: usize) -> Vec<HfFile> {
        for f in &mut files {
            f.sha256 = f.sha256.as_ref().map(|h| format!("{n:x}{h}"));
        }
        files
    }

    #[test]
    fn identical_copies_become_one_row_led_by_the_most_downloaded_upload() {
        let repos = ["a/Cool-Basalt", "b/Cool-Basalt", "c/Cool-Basalt", "d/Cool-Basalt"];
        let mut listings = HashMap::new();
        for (i, r) in repos.iter().enumerate() {
            // d holds different files
            listings.insert(r.to_string(), with_hash(basalt_files(&tree()), if i == 3 { 9 } else { 0 }));
        }
        let mut stats = HashMap::new();
        stats.insert("a/Cool-Basalt".to_string(), RepoStats { downloads: Some(5), updated: None, base_model: None });
        stats.insert("b/Cool-Basalt".to_string(), RepoStats { downloads: Some(500), updated: Some("2026-12-01T00:00:00.000Z".into()), base_model: None });
        let cat = build_catalog(&BuildInput {
            listings,
            community_repos: repos.iter().map(|s| s.to_string()).collect(),
            stats,
            ..Default::default()
        });
        assert_eq!(cat.len(), 2, "{:?}", cat.iter().map(|m| &m.id).collect::<Vec<_>>());
        let main = cat.iter().find(|m| m.uploads.len() == 3).expect("one row holds three copies");
        assert_eq!(main.id, "b/Cool-Basalt");
        assert_eq!(main.downloads, Some(500));
        assert_eq!(main.updated.as_deref(), Some("2026-12-01T00:00:00.000Z"));
        let up: Vec<_> = main.uploads.iter().map(|u| u.uploader.as_str()).collect();
        assert_eq!(up, ["b", "a", "c"], "most downloaded first");
        assert!(cat.iter().any(|m| m.id == "d/Cool-Basalt" && m.uploads.is_empty()));
    }

    #[test]
    fn copies_without_hashes_are_never_called_identical() {
        let mut listings = HashMap::new();
        let bare = |f: Vec<HfFile>| f.into_iter().map(|mut x| { x.sha256 = None; x }).collect::<Vec<_>>();
        listings.insert("a/X-Basalt".to_string(), bare(basalt_files(&tree())));
        listings.insert("b/X-Basalt".to_string(), bare(basalt_files(&tree())));
        let cat = build_catalog(&BuildInput {
            listings,
            community_repos: vec!["a/X-Basalt".into(), "b/X-Basalt".into()],
            ..Default::default()
        });
        assert_eq!(cat.len(), 2);
    }

    #[test]
    fn old_short_ids_find_a_model_only_when_one_repo_has_the_name() {
        let mk = |repo: &str| simple_model(repo, Vec::new(), Source::Community, None);
        let one = vec![mk("a/Cool-Basalt"), mk("a/Other-Basalt")];
        assert_eq!(find_model(&one, "Cool-Basalt").map(|m| m.id.as_str()), Some("a/Cool-Basalt"));
        assert!(id_matches(&one, "Cool-Basalt", "a/Cool-Basalt"));
        assert!(!id_matches(&one, "Cool-Basalt", "a/Other-Basalt"));
        let two = vec![mk("a/Cool-Basalt"), mk("b/Cool-Basalt")];
        assert!(find_model(&two, "Cool-Basalt").is_none(), "two repos share the name: no guess");
        assert!(find_model(&two, "b/Cool-Basalt").is_some());
    }

    #[test]
    fn found_repositories_are_capped_and_forgotten_after_30_days() {
        let dir = tempfile::tempdir().unwrap();
        let day = 24 * 60 * 60;
        let now = 100 * day;
        // an old plain-list file (no dates) still loads, as "found now"
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        std::fs::write(dir.path().join("config/found-community.json"), r#"["old/Plain-Basalt"]"#).unwrap();
        assert_eq!(load_found_entries(dir.path(), now).len(), 1);
        remember_found_at(dir.path(), &["a/One-Basalt".to_string()], now - 40 * day).unwrap();
        let kept = load_found_entries(dir.path(), now);
        assert!(kept.iter().all(|(r, _)| r != "a/One-Basalt"), "40 days old: forgotten");
        let many: Vec<String> = (0..80).map(|i| format!("u/M{i}-Basalt")).collect();
        remember_found_at(dir.path(), &many, now).unwrap();
        assert_eq!(load_found_entries(dir.path(), now).len(), FOUND_MAX);
    }

    /// INVESTIGATION (fails today): mirrors of one upload by several uploaders (identical files) each become a row,
    /// and rows from different uploaders with the same repo name share one `id`.
    #[test]
    fn investigate_mirrors_and_shared_ids_show_as_repeats() {
        let repos = [
            "jesdga/DeepSeek-V4.1-Flash-1017-Basalt",
            "J/DeepSeek-V4.1-Flash-1017-Basalt",
            "mirror1/DeepSeek-V4.1-Flash-1017-Basalt",
            "mirror2/DeepSeek-V4.1-Flash-1017-Basalt",
        ];
        let mut listings = HashMap::new();
        for r in repos {
            listings.insert(r.to_string(), basalt_files(&tree()));
        }
        let cat = build_catalog(&BuildInput {
            listings,
            community_repos: repos.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        });
        let mut ids: Vec<_> = cat.iter().map(|m| m.id.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), cat.len(), "ids must be unique (React key, download and file matching use id): {} rows, {} ids", cat.len(), ids.len());
        // Same files (same size + hashes) under different uploaders should collapse to one row with "also at".
        let mut sigs: Vec<_> = cat.iter().map(|m| m.packs.iter().map(|p| (p.total_size, p.parts.iter().map(|x| x.sha256.clone()).collect::<Vec<_>>())).collect::<Vec<_>>()).collect();
        sigs.sort();
        sigs.dedup();
        assert_eq!(sigs.len(), cat.len(), "{} rows hold only {} distinct sets of files", cat.len(), sigs.len());
    }

    #[test]
    fn community_and_added_models_are_labelled() {
        let mut listings = HashMap::new();
        listings.insert("someone/Cool-Basalt".to_string(), basalt_files(&tree()));
        let cat = build_catalog(&BuildInput {
            basalt: Vec::new(),
            listings,
            community_repos: vec!["someone/Cool-Basalt".into()],
            added: vec![AddedModel {
                repo: "me/Mine".into(),
                packs: group_packs(&tree()),
            }],
            ..Default::default()
        });
        assert_eq!(cat.len(), 2);
        assert_eq!(cat[0].source, Source::Community);
        assert_eq!(cat[0].name, "Cool");
        assert_eq!(cat[1].source, Source::AddedByMe);
    }

    #[test]
    fn inspects_listings() {
        let gguf = vec![HfFile {
            path: "m.Q4_K_M.gguf".into(),
            size: 5,
            sha256: None,
        }];
        let i = inspect_listing("a/b", &gguf);
        assert!(i.gguf_only);
        assert_eq!(i.message, GGUF_MESSAGE);
        let i = inspect_listing("a/b", &tree());
        assert!(!i.gguf_only);
        assert_eq!(i.packs.len(), 2);
        let i = inspect_listing("a/b", &[]);
        assert!(i.packs.is_empty() && !i.gguf_only);
    }

    #[test]
    fn sources_and_added_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(get_sources(dir.path()).unwrap(), Sources::default());
        let s = Sources {
            community: false,
            ..Sources::default()
        };
        set_sources(dir.path(), &s).unwrap();
        assert_eq!(get_sources(dir.path()).unwrap(), s);
        add_model(
            dir.path(),
            AddedModel {
                repo: "me/x".into(),
                packs: vec![],
            },
        )
        .unwrap();
        add_model(
            dir.path(),
            AddedModel {
                repo: "me/x".into(),
                packs: vec![],
            },
        )
        .unwrap();
        assert_eq!(load_added(dir.path()).unwrap().len(), 1);
        remove_added(dir.path(), "me/x").unwrap();
        assert!(load_added(dir.path()).unwrap().is_empty());
    }

    async fn service(server: &MockServer, dir: &Path) -> CatalogService {
        let mut s =
            CatalogService::new(dir.to_path_buf(), None, Arc::new(MemoryStore::default())).unwrap();
        s.hf_base = server.uri();
        s.catalog_url = format!("{}/catalog.json", server.uri());
        s
    }

    #[tokio::test]
    async fn fetches_listing_with_the_token_and_validates_it() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/whoami-v2"))
            .and(header("authorization", "Bearer hf_good"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/whoami-v2"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/models/jesdga/Qwen4-35B-A3B-Basalt/tree/main"))
            .and(query_param("recursive", "true"))
            .and(header("authorization", "Bearer hf_good"))
            .respond_with(ResponseTemplate::new(200).set_body_string(TREE))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let svc = service(&server, dir.path()).await;
        assert!(svc.set_hf_token("hf_bad").await.is_err());
        assert!(!svc.has_hf_token());
        svc.set_hf_token("hf_good").await.unwrap();
        assert!(svc.has_hf_token());
        let files = svc
            .fetch_listing("jesdga/Qwen4-35B-A3B-Basalt")
            .await
            .unwrap();
        assert_eq!(files.len(), 6);
        let i = svc
            .inspect_link("https://huggingface.co/jesdga/Qwen4-35B-A3B-Basalt")
            .await
            .unwrap();
        assert_eq!(i.packs.len(), 2);
        let i = svc.inspect_link("https://example.com/x/y").await.unwrap();
        assert_eq!(i.message, NOT_HF_MESSAGE);
        svc.clear_hf_token().unwrap();
        assert!(!svc.has_hf_token());
    }

    #[tokio::test]
    async fn catalog_survives_the_network_being_down_and_caches_listings() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/models/jesdga/Qwen4-35B-A3B-Basalt/tree/main"))
            .respond_with(ResponseTemplate::new(200).set_body_string(TREE))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/models"))
            .and(query_param("search", "Basalt"))
            .respond_with(ResponseTemplate::new(200).set_body_string("[]"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/catalog.json"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let svc = service(&server, dir.path()).await;
        let first = svc.get_catalog().await.unwrap();
        let q = first.iter().find(|m| m.id == "Qwen4-35B-A3B").unwrap();
        assert_eq!(q.packs.len(), 2);
        // Second call: the Qwen4 listing is cached (expect(1) above would fail otherwise).
        let second = svc.get_catalog().await.unwrap();
        assert_eq!(first.len(), second.len());
    }
    #[tokio::test]
    async fn p37_search_keeps_only_repositories_with_basalt_files_and_shows_them_as_community() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/models"))
            .and(query_param("search", "tiny basalt"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"[{"id":"alice/Tiny-Basalt","downloads":5,"likes":1},
                    {"id":"bob/Only-GGUF","downloads":9},
                    {"id":"carol/Locked","gated":"auto"}]"#,
            ))
            .mount(&server)
            .await;
        let basalt_tree = r#"[{"type":"file","path":"Tiny-NVFP4.basalt","size":1000,
            "lfs":{"oid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}]"#;
        let gguf_tree = r#"[{"type":"file","path":"x.gguf","size":10}]"#;
        Mock::given(method("GET"))
            .and(path("/api/models/alice/Tiny-Basalt/tree/main"))
            .respond_with(ResponseTemplate::new(200).set_body_string(basalt_tree))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/models/bob/Only-GGUF/tree/main"))
            .respond_with(ResponseTemplate::new(200).set_body_string(gguf_tree))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let svc = service(&server, dir.path()).await;
        let found = svc.search_hf("tiny").await.unwrap();
        assert_eq!(found.len(), 1);
        let r = &found[0];
        assert_eq!((r.repo.as_str(), r.uploader.as_str()), ("alice/Tiny-Basalt", "alice"));
        assert!(r.community);
        assert_eq!(r.packs[0].parts[0].size, 1000);
        // It is remembered, so the Models list can download it like any other model.
        assert_eq!(load_found(dir.path()), vec!["alice/Tiny-Basalt"]);
        let hidden = Sources {
            community: false,
            ..Sources::default()
        };
        set_sources(dir.path(), &hidden).unwrap();
        Mock::given(method("GET"))
            .and(path("/catalog.json"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/models/jesdga/Qwen4-35B-A3B-Basalt/tree/main"))
            .respond_with(ResponseTemplate::new(200).set_body_string(TREE))
            .mount(&server)
            .await;
        let cat = svc.get_catalog().await.unwrap();
        let m = cat.iter().find(|m| m.repo == "alice/Tiny-Basalt").unwrap();
        assert_eq!(m.source, Source::Community);
        assert!(svc.search_hf(&"x".repeat(101)).await.is_err());
    }
}
