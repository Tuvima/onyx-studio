//! P8: turns the simple settings, this PC and Basalt's memory plan into a Basalt config (v2).

use crate::catalog::{Ability, CatalogModel};
use crate::download::LocalModel;
use crate::error::{OnyxError, Result};
use crate::hardware::{DriveInfo, DriveKind, HardwareReport, OsFamily};
use crate::plan::{fit_from_plan, run_plan_auto_with, Fit, Plan};
use crate::power::{IdleMode, PowerSettings};
use crate::store::{load_json, save_json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SCHEMA: &str = include_str!("../catalog/basalt_config.schema.json");

/// How much of a chat or document the AI can remember.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConversationLength {
    Standard,
    Long,
    Longest,
}

/// How hard the model thinks before answering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Thinking {
    Off,
    Quick,
    Deep,
}

/// The three choices of the Simple view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SimpleSettings {
    pub conversation_length: ConversationLength,
    pub thinking: Thinking,
    pub save_memory: bool,
}

impl Default for SimpleSettings {
    fn default() -> Self {
        SimpleSettings {
            conversation_length: ConversationLength::Long,
            thinking: Thinking::Deep,
            save_memory: false,
        }
    }
}

/// A saved combination of settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub name: String,
    pub simple: SimpleSettings,
    #[serde(default)]
    pub advanced: BTreeMap<String, Value>,
}

/// Everything the Settings screen edits.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub simple: SimpleSettings,
    /// Overrides in Basalt's own names (only keys the config schema knows). They win over the automatic values.
    pub advanced: BTreeMap<String, Value>,
    pub presets: Vec<Preset>,
    /// Sites the person chose "Don't ask again" for before a link opens in their browser (host names only).
    /// Changed only through [`add_trusted_link_site`] and [`reset_trusted_link_sites`]; saving the settings
    /// screen never overwrites it.
    pub trusted_link_sites: Vec<String>,
    /// What Auto-tune found for each model (key: model id; values in Basalt's own names). Applied only when that
    /// model starts, on top of `advanced`. Changed only by Auto-tune's Keep and Undo; saving the settings screen
    /// never overwrites it (it only drops a key the person has just set by hand).
    pub tuned: BTreeMap<String, BTreeMap<String, Value>>,
    /// True once the person changed conversation length, thinking or Save memory themselves. Until then (and
    /// while all three still have their starting values) Onyx Studio may pick safer values when memory is short.
    pub simple_by_hand: bool,
}

/// Basalt's own "RAM low" guard (`--ram-reserve`, as seen in its log: "RAM low (… MiB free < 2048 MiB guard)").
pub const RAM_GUARD_MIB: u64 = 2048;
/// Below this much free memory at start the recommended settings turn cautious: the guard plus 1 GiB of room,
/// because other programs keep taking memory while the model loads.
pub const LOW_RAM_BELOW_MIB: u64 = RAM_GUARD_MIB + 1024;

/// What Onyx Studio noticed about free memory (shown on the settings card).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryAdvice {
    /// Free memory when the PC was last checked, in MiB.
    pub free_mib: u64,
    /// True when the cautious values are in use (the person hasn't chosen the three settings by hand).
    pub applied: bool,
    /// Plain words for the card, for example "Only about 2 GB of memory is free right now."
    pub message: String,
}

/// True while Basalt is loading or loaded (starting or running; asleep means the model was unloaded), when free memory is
/// mostly what the AI itself took and the low-memory advice would be misleading.
pub fn ai_holds_memory(state: crate::server::ServerState) -> bool {
    use crate::server::ServerState::*;
    matches!(state, Starting | Running)
}

/// The cautious advice for this PC, or None when there is enough free memory.
pub fn memory_advice(settings: &Settings, hardware: &HardwareReport) -> Option<MemoryAdvice> {
    let free_mib = hardware.ram.available_bytes >> 20;
    if free_mib >= LOW_RAM_BELOW_MIB {
        return None;
    }
    let by_hand = settings.simple_by_hand || settings.simple != SimpleSettings::default();
    let gb = free_mib as f64 / 1024.0;
    let how = if by_hand {
        "Your own choices are kept; a shorter conversation length or Save memory would help."
    } else {
        "So Onyx Studio picked a standard conversation length and Save memory for now."
    };
    Some(MemoryAdvice {
        free_mib,
        applied: !by_hand,
        message: format!("Only about {gb:.0} GB of memory is free right now. {how}"),
    })
}

/// The settings to plan and start with: the person's own, except that when memory is short and they haven't
/// chosen by hand, the conversation length is Standard and Save memory is on.
pub fn effective_settings(settings: &Settings, hardware: &HardwareReport) -> Settings {
    let mut s = settings.clone();
    if memory_advice(settings, hardware).is_some_and(|a| a.applied) {
        s.simple.conversation_length = ConversationLength::Standard;
        s.simple.save_memory = true;
    }
    s
}

impl Settings {
    /// The advanced settings in force for one model: `advanced` with that model's Auto-tune results on top.
    pub fn effective_advanced(&self, model_id: &str) -> BTreeMap<String, Value> {
        let mut m = self.advanced.clone();
        if let Some(t) = self.tuned.get(model_id) {
            for (k, v) in t {
                m.insert(k.clone(), v.clone());
            }
        }
        m
    }
}

/// The model being served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigModel {
    /// Path of the `.basalt` file (first part), written to the config as is.
    pub path: String,
    /// Catalog id, used for the short name.
    pub id: String,
    /// The model's own largest context (0 = unknown).
    pub max_context: u64,
    pub reads_images: bool,
}

impl ConfigModel {
    /// Builds it from a local file and, when known, its catalog entry.
    pub fn from_local(local: &LocalModel, catalog: Option<&CatalogModel>) -> Self {
        ConfigModel {
            path: local.path.to_string_lossy().to_string(),
            id: catalog
                .map(|c| c.id.clone())
                .unwrap_or_else(|| local.file.trim_end_matches(".basalt").to_string()),
            max_context: catalog.map(|c| c.max_context).unwrap_or(0),
            reads_images: catalog.is_some_and(|c| c.abilities.contains(&Ability::Pictures)),
        }
    }
}

/// How the server is reached and started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerContext {
    pub port: u16,
    /// Let other devices use this PC (listen on every address; needs an API key given on the command line).
    pub share_with_devices: bool,
    /// Onyx Studio was started by the operating system, so the model loads on first use.
    pub started_by_os: bool,
}

impl Default for ServerContext {
    fn default() -> Self {
        ServerContext {
            port: 8080,
            share_with_devices: false,
            started_by_os: false,
        }
    }
}

fn settings_file(app_dir: &Path) -> PathBuf {
    app_dir.join("config").join("settings.json")
}

/// Reads the saved settings (defaults when none).
pub fn load_settings(app_dir: &Path) -> Result<Settings> {
    let s: Settings = load_json(&settings_file(app_dir))?;
    Ok(s)
}

/// Checks and saves the settings.
pub fn save_settings(app_dir: &Path, settings: &Settings) -> Result<()> {
    validate_advanced(&settings.advanced)?;
    for p in &settings.presets {
        validate_advanced(&p.advanced)?;
    }
    validate_presets(&settings.presets)?;
    // The trusted-sites list has its own commands; a screen holding an older copy must not undo them.
    let mut to_save = settings.clone();
    // A damaged settings file must not block the save that repairs it, so a failed read keeps no sites.
    let on_disk = load_settings(app_dir).unwrap_or_default();
    to_save.trusted_link_sites = on_disk.trusted_link_sites;
    // Auto-tune results have their own commands too. A setting the person just changed by hand wins over (and
    // so replaces) a tuned value for the same key.
    let mut tuned = on_disk.tuned;
    for t in tuned.values_mut() {
        t.retain(|k, _| settings.advanced.get(k) == on_disk.advanced.get(k));
    }
    tuned.retain(|_, t| !t.is_empty());
    to_save.tuned = tuned;
    save_json(&settings_file(app_dir), &to_save)
}

/// Saves the settings exactly as given, without the "keep what the other commands own" step. Only for those commands
/// themselves (Auto-tune's Keep and Undo).
pub(crate) fn save_settings_exact(app_dir: &Path, settings: &Settings) -> Result<()> {
    validate_advanced(&settings.advanced)?;
    save_json(&settings_file(app_dir), settings)
}

/// The sites that open without the "Open this page in your browser?" question.
pub fn get_trusted_link_sites(app_dir: &Path) -> Result<Vec<String>> {
    Ok(load_settings(app_dir)?.trusted_link_sites)
}

/// Stops asking before opening links to `host`. Returns the new list.
pub fn add_trusted_link_site(app_dir: &Path, host: &str) -> Result<Vec<String>> {
    let host = host.trim().to_ascii_lowercase();
    if host.is_empty()
        || host.len() > 253
        || host.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '@' | '?' | '#')
        })
    {
        return Err(OnyxError::Invalid("That isn't a web site name.".into()));
    }
    let mut s = load_settings(app_dir)?;
    if !s.trusted_link_sites.contains(&host) {
        s.trusted_link_sites.push(host);
        save_json(&settings_file(app_dir), &s)?;
    }
    Ok(s.trusted_link_sites)
}

/// Asks again for every site.
pub fn reset_trusted_link_sites(app_dir: &Path) -> Result<()> {
    let mut s = load_settings(app_dir)?;
    if !s.trusted_link_sites.is_empty() {
        s.trusted_link_sites.clear();
        save_json(&settings_file(app_dir), &s)?;
    }
    Ok(())
}

/// Names of the presets that ship with Onyx Studio. They can't be reused or deleted.
pub const BUILT_IN_PRESET_NAMES: [&str; 3] = ["Recommended", "Longest memory", "Fastest replies"];

/// The presets that ship with Onyx Studio (the same values the Settings screen offers).
pub fn built_in_presets() -> Vec<Preset> {
    let preset = |name: &str, conversation_length, thinking, save_memory| Preset {
        name: name.to_string(),
        simple: SimpleSettings {
            conversation_length,
            thinking,
            save_memory,
        },
        advanced: BTreeMap::new(),
    };
    vec![
        preset(
            "Recommended",
            ConversationLength::Long,
            Thinking::Deep,
            false,
        ),
        preset(
            "Longest memory",
            ConversationLength::Longest,
            Thinking::Deep,
            true,
        ),
        preset(
            "Fastest replies",
            ConversationLength::Standard,
            Thinking::Off,
            false,
        ),
    ]
}

/// The name of the saved or built-in preset that matches these settings exactly, or "Custom".
pub fn preset_name_for(settings: &Settings) -> String {
    let matches = |p: &Preset| p.simple == settings.simple && p.advanced == settings.advanced;
    settings
        .presets
        .iter()
        .chain(built_in_presets().iter())
        .find(|p| matches(p))
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Custom".to_string())
}

/// Longest preset name.
pub const PRESET_NAME_MAX: usize = 40;

/// Checks one preset name: already trimmed, 1 to 40 characters, not a built-in name.
pub fn validate_preset_name(name: &str) -> Result<()> {
    let n = name.chars().count();
    if name.trim() != name || n == 0 {
        return Err(OnyxError::Invalid(
            "Give the preset a name (no spaces at the start or end).".into(),
        ));
    }
    if n > PRESET_NAME_MAX {
        return Err(OnyxError::Invalid(format!(
            "Preset names can be up to {PRESET_NAME_MAX} characters."
        )));
    }
    if BUILT_IN_PRESET_NAMES
        .iter()
        .any(|b| b.eq_ignore_ascii_case(name))
    {
        return Err(OnyxError::Invalid(format!(
            "“{name}” is already a built-in preset."
        )));
    }
    Ok(())
}

/// Checks the saved presets: valid names, and no two the same (ignoring capital letters).
pub fn validate_presets(presets: &[Preset]) -> Result<()> {
    let mut seen: Vec<String> = Vec::new();
    for p in presets {
        validate_preset_name(&p.name)?;
        let key = p.name.to_lowercase();
        if seen.contains(&key) {
            return Err(OnyxError::Invalid(format!(
                "You already have a preset called “{}”.",
                p.name
            )));
        }
        seen.push(key);
    }
    Ok(())
}

/// Adds a preset holding the current simple and advanced values (the name is trimmed first).
pub fn add_preset(settings: &Settings, name: &str) -> Result<Settings> {
    let mut next = settings.clone();
    next.presets.push(Preset {
        name: name.trim().to_string(),
        simple: settings.simple,
        advanced: settings.advanced.clone(),
    });
    validate_presets(&next.presets)?;
    Ok(next)
}

/// Removes a user preset by name (built-in presets are not stored, so they can't be removed).
pub fn remove_preset(settings: &Settings, name: &str) -> Settings {
    let mut next = settings.clone();
    next.presets.retain(|p| p.name != name);
    next
}

fn schema() -> Value {
    serde_json::from_str(SCHEMA).unwrap_or(Value::Null)
}

fn keys_at(v: &Value, path: &[&str]) -> Vec<String> {
    let mut cur = v;
    for p in path {
        cur = &cur[*p];
    }
    cur.as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

/// Settings keys for the model entry (model settings and engine flags).
pub fn model_keys() -> Vec<String> {
    let s = schema();
    let mut k = keys_at(&s, &["$defs", "modelSettings", "properties"]);
    k.extend(keys_at(&s, &["$defs", "engineFlags", "properties"]));
    k.extend(keys_at(
        &s,
        &["properties", "models", "items", "properties"],
    ));
    k
}

/// Settings keys for the `server` section.
pub fn server_keys() -> Vec<String> {
    keys_at(&schema(), &["properties", "server", "properties"])
}

/// Refuses advanced keys that Basalt's config does not know.
pub fn validate_advanced(advanced: &BTreeMap<String, Value>) -> Result<()> {
    let (m, s) = (model_keys(), server_keys());
    for k in advanced.keys() {
        if !m.contains(k) && !s.contains(k) {
            return Err(OnyxError::Invalid(format!(
                "“{k}” isn't a Basalt setting that Onyx Studio can change."
            )));
        }
    }
    Ok(())
}

/// Largest power of two not above `n` (0 when `n` is 0).
pub fn pow2_floor(n: u64) -> u64 {
    if n == 0 {
        0
    } else {
        1u64 << (63 - n.leading_zeros())
    }
}

/// The KV type for the settings.
pub fn kv_for(simple: &SimpleSettings) -> &'static str {
    if simple.save_memory {
        "nvfp4"
    } else {
        "int8"
    }
}

/// The KV type the model really takes: the settings' choice when the plan lists it (Basalt lists the formats the
/// model accepts), else the one Basalt planned with (a model that refused Onyx's choice was planned again with one
/// it accepts, such as Gemma 4's fp8 in place of int8).
pub fn kv_planned<'a>(simple: &SimpleSettings, plan: &'a Plan) -> &'a str {
    let wanted = kv_for(simple);
    if plan.kv.is_empty() || plan.largest_context.is_empty() || plan.largest_context.contains_key(wanted) {
        wanted
    } else {
        &plan.kv
    }
}

/// The context to ask Basalt to plan for, before its answer is known.
pub fn requested_context(simple: &SimpleSettings, model_max: u64) -> u64 {
    match simple.conversation_length {
        ConversationLength::Standard => 32_768,
        ConversationLength::Long => 131_072,
        ConversationLength::Longest => {
            if model_max > 0 {
                model_max
            } else {
                1_048_576
            }
        }
    }
}

/// The context that goes into the config, given the plan: the choice, held to what the plan says starts.
pub fn resolve_context(simple: &SimpleSettings, plan: &Plan, model_max: u64) -> u64 {
    let kv = kv_planned(simple, plan);
    let starts = plan
        .largest_context
        .get(kv)
        .map(|l| l.starts)
        .filter(|s| *s > 0);
    let cap_model = |n: u64| if model_max > 0 { n.min(model_max) } else { n };
    match simple.conversation_length {
        ConversationLength::Longest => cap_model(starts.unwrap_or(131_072)),
        other => {
            let want = if other == ConversationLength::Standard {
                32_768
            } else {
                131_072
            };
            let capped = starts.map_or(want, |s| want.min(s));
            pow2_floor(cap_model(capped)).max(crate::plan::MIN_USEFUL_CONTEXT)
        }
    }
}

fn norm_path(s: &str) -> String {
    s.replace('\\', "/").to_ascii_lowercase()
}

/// The kind of drive a path is on.
pub fn drive_kind_for(path: &str, drives: &[DriveInfo]) -> Option<DriveKind> {
    let p = norm_path(path);
    drives
        .iter()
        .filter(|d| {
            let m = norm_path(&d.mount);
            let m = m.trim_end_matches('/');
            p.starts_with(m)
                && (m.is_empty() || p.len() == m.len() || p.as_bytes().get(m.len()) == Some(&b'/'))
        })
        .max_by_key(|d| d.mount.len())
        .map(|d| d.kind)
}

/// A short name for the API: `Qwen4-35B-A3B` → `qwen4`, `Gemma-4-12B` → `gemma-4`.
pub fn short_alias(id: &str) -> String {
    let lower = id.to_ascii_lowercase();
    let mut parts = lower.split('-');
    let first = parts.next().unwrap_or("model");
    match parts.next() {
        Some(second)
            if !second.is_empty()
                && second.chars().all(|c| c.is_ascii_digit() || c == '.')
                && !first.chars().any(|c| c.is_ascii_digit()) =>
        {
            format!("{first}-{second}")
        }
        _ => first.to_string(),
    }
}

/// Builds the Basalt config (v2) for one model.
pub fn build_config(
    model: &ConfigModel,
    hardware: &HardwareReport,
    plan: &Plan,
    settings: &Settings,
    power: &PowerSettings,
    ctx: &ServerContext,
) -> Result<Value> {
    validate_advanced(&settings.advanced)?;
    let adjusted = effective_settings(settings, hardware);
    let settings = &adjusted;
    let entry = build_entry(model, hardware, plan, settings, power, &first_card(hardware));
    let server = build_server(settings, ctx);
    Ok(json!({ "version": 2, "models": [Value::Object(entry)], "server": Value::Object(server) }))
}

/// The first graphics card Basalt can run on (card 0 when none is recognised): where a single model goes unless
/// the person chose cards in Advanced. An older card at number 0 is skipped.
pub fn first_card(hardware: &HardwareReport) -> String {
    crate::router::router_cards(hardware)
        .first()
        .copied()
        .unwrap_or(0)
        .to_string()
}

/// PCs with this much memory or more (24 GB; Windows reports a little less than what is fitted) keep a smaller safety
/// margin free.
const LARGE_RAM_BYTES: u64 = 23 * 1024 * 1024 * 1024;

/// The RAM Basalt keeps free for the rest of the PC (its `ram-reserve-mib`): 1 GB on PCs with 24 GB or more, where
/// Basalt's own 2 GB margin stopped answers while plenty was still free; Basalt's default (nothing written) below.
pub(crate) fn ram_reserve_mib(hardware: &HardwareReport) -> Option<u64> {
    (hardware.ram.total_bytes >= LARGE_RAM_BYTES).then_some(1024)
}

/// One model entry of the config, on graphics card `gpu`. P39 writes several of these for the router.
pub(crate) fn build_entry(
    model: &ConfigModel,
    hardware: &HardwareReport,
    plan: &Plan,
    settings: &Settings,
    power: &PowerSettings,
    gpu: &str,
) -> Map<String, Value> {
    let simple = &settings.simple;
    let kv = kv_planned(simple, plan);

    let mut entry = Map::new();
    entry.insert("model".into(), json!(model.path));
    entry.insert("alias".into(), json!(short_alias(&model.id)));
    entry.insert("gpu".into(), json!(gpu));
    entry.insert("kv".into(), json!(kv));
    entry.insert(
        "max-context".into(),
        json!(resolve_context(simple, plan, model.max_context)),
    );
    if model.reads_images {
        entry.insert("vision".into(), json!("dynamic"));
    }
    let direct = matches!(
        drive_kind_for(&model.path, &hardware.drives),
        Some(DriveKind::Nvme | DriveKind::Ssd)
    );
    entry.insert(
        "ple-io".into(),
        json!(if direct { "direct" } else { "ram" }),
    );
    if plan.mmap_experts || plan.host_total > plan.host_available {
        entry.insert("mmap-experts".into(), json!(true));
    }
    entry.insert("checkpoint-pool-mib".into(), json!(1024));
    if let Some(mib) = ram_reserve_mib(hardware) {
        entry.insert("ram-reserve-mib".into(), json!(mib));
    }
    match simple.thinking {
        Thinking::Off => {
            entry.insert("reasoning-effort".into(), json!("none"));
        }
        Thinking::Quick => {
            entry.insert("reasoning-effort".into(), json!("low"));
        }
        Thinking::Deep => {}
    }
    if power.idle_mode == IdleMode::Idle && power.idle_minutes > 0 {
        let secs = u64::from(power.idle_minutes) * 60;
        if hardware.os.family == OsFamily::Linux {
            entry.insert("idle-sleep".into(), json!(secs));
        } else {
            entry.insert("idle-unload".into(), json!(secs));
        }
    }
    let mk = model_keys();
    for (k, v) in &settings.effective_advanced(&model.id) {
        // An Advanced memory format this model doesn't take (Basalt lists the ones it does) would stop its start.
        if k == "kv"
            && !plan.largest_context.is_empty()
            && v.as_str().is_some_and(|f| !plan.largest_context.contains_key(f))
        {
            continue;
        }
        if mk.contains(k) {
            entry.insert(k.clone(), v.clone());
        }
    }
    // Settings kept for every model (Advanced, Auto-tune) that this model's engine does not take would stop its start.
    if !plan.arch.is_empty() {
        if plan.arch != "qwen4exp" {
            for k in QWEN4EXP_ONLY {
                entry.remove(*k);
            }
        }
        if ONE_SLOT_ARCHS.contains(&plan.arch.as_str()) {
            entry.remove("max-running");
        }
    }
    // Auto-tune's learned placement lives in Onyx's own folder; each model gets its own file there.
    if let Some(p) = entry.get("expert-profile-save").and_then(Value::as_str) {
        let p = Path::new(p);
        if let Some(dir) = p.parent().filter(|d| d.file_name().is_some_and(|n| n == EXPERT_PROFILES_DIR)) {
            let own = expert_profile_path(dir, &model.id);
            entry.insert("expert-profile-save".into(), json!(own.display().to_string()));
        }
    }
    // Basalt refuses `gpu-mode` unless `gpu` names two or more cards.
    let several = entry
        .get("gpu")
        .and_then(Value::as_str)
        .is_some_and(|g| g.contains(',') || g == "all");
    if !several {
        entry.remove("gpu-mode");
        entry.remove("gpu-share");
    }
    entry
}

/// The `server` block: where Basalt listens, plus the advanced settings that belong to the server.
pub(crate) fn build_server(settings: &Settings, ctx: &ServerContext) -> Map<String, Value> {
    let mut server = Map::new();
    server.insert(
        "host".into(),
        json!(if ctx.share_with_devices {
            "0.0.0.0"
        } else {
            "127.0.0.1"
        }),
    );
    server.insert("port".into(), json!(ctx.port));
    if ctx.started_by_os {
        server.insert("lazy".into(), json!(true));
    }
    let (mk, sk) = (model_keys(), server_keys());
    for (k, v) in &settings.advanced {
        if !mk.contains(k) && sk.contains(k) {
            server.insert(k.clone(), v.clone());
        }
    }
    server
}

/// Everything needed to plan and build.
pub struct ConfigRequest<'a> {
    pub basalt_dir: &'a Path,
    pub env: &'a [(String, String)],
    pub model: &'a ConfigModel,
    pub hardware: &'a HardwareReport,
    pub settings: &'a Settings,
    pub power: &'a PowerSettings,
    pub server: &'a ServerContext,
}

/// Runs Basalt's plan for the settings (twice for "Longest", whose size is only known from the first answer).
/// The Advanced "Where model parts live" choice (`mmap-experts`), when the user set one.
pub fn user_mmap_choice(settings: &Settings) -> Option<bool> {
    settings
        .advanced
        .get("mmap-experts")
        .and_then(Value::as_bool)
}

pub async fn plan_for_settings(req: &ConfigRequest<'_>) -> Result<(Plan, u64)> {
    let adjusted = effective_settings(req.settings, req.hardware);
    let req = &ConfigRequest {
        settings: &adjusted,
        ..*req
    };
    // A pool starts one single-card engine per card, each holding the whole model: every card is checked, and the
    // tightest one decides (the same check the Settings preview makes).
    if let Some(cards) = pool_cards(req.settings) {
        let mut worst: Option<(Plan, u64)> = None;
        for card in cards {
            let (plan, ctx) = plan_for_settings_on(req, &card).await?;
            let rank = |p: &Plan| match p.verdict {
                crate::plan::Verdict::Fits => 2u8,
                crate::plan::Verdict::Ram => 1,
                crate::plan::Verdict::No => 0,
            };
            let free = |p: &Plan| p.split.as_ref().map(|s| s.free);
            let tighter = worst.as_ref().is_none_or(|(w, _)| {
                rank(&plan) < rank(w) || (rank(&plan) == rank(w) && free(&plan) < free(w))
            });
            if tighter {
                worst = Some((plan, ctx));
            }
        }
        if let Some(w) = worst {
            return Ok(w);
        }
    }
    let (mut gpu, mut extra) = planned_gpu(req.settings);
    if !req.settings.advanced.contains_key("gpu") {
        gpu = first_card(req.hardware);
    }
    extra.extend(max_running_args(req.settings));
    plan_for_settings_with(req, &gpu, &extra).await
}

/// [`plan_for_settings`] for graphics card `gpu` (the router plans each model on its own card).
pub async fn plan_for_settings_on(req: &ConfigRequest<'_>, gpu: &str) -> Result<(Plan, u64)> {
    let adjusted = effective_settings(req.settings, req.hardware);
    let req = &ConfigRequest {
        settings: &adjusted,
        ..*req
    };
    let extra = max_running_args(req.settings);
    plan_for_settings_with(req, gpu, &extra).await
}

/// The cards the person chose in Advanced (`gpu`, `gpu-mode`): Basalt's `--gpu` value and the `--gpu-mode`
/// option for the plan. One card (`"0"`) and no extra options when nothing was chosen.
pub fn gpu_choice(settings: &Settings) -> (String, Vec<String>) {
    let gpu = match settings.advanced.get("gpu") {
        Some(Value::String(g)) if !g.is_empty() => g.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => "0".to_string(),
    };
    let several = gpu.contains(',') || gpu == "all";
    let extra = match settings.advanced.get("gpu-mode").and_then(Value::as_str) {
        Some(m) if several => vec!["--gpu-mode".to_string(), m.to_string()],
        _ => Vec::new(),
    };
    (gpu, extra)
}

/// The cards and options the memory planner is asked about for the person's choice. Like [`gpu_choice`], except
/// for `gpu-mode pool`: that is the server's mode (one single-card engine per card, each needing room for the whole
/// model and its own KV), and the engine's `--gpu-plan` takes only peer, split and tensor
/// (docs/configuration/gpus.md). A pool is planned as one replica, on its first card.
pub fn planned_gpu(settings: &Settings) -> (String, Vec<String>) {
    let (gpu, extra) = gpu_choice(settings);
    if extra.get(1).map(String::as_str) == Some("pool") {
        let first = if gpu == "all" {
            "0".to_string()
        } else {
            gpu.split(',').next().unwrap_or("0").trim().to_string()
        };
        return (first, Vec::new());
    }
    (gpu, extra)
}

/// The cards of a `gpu-mode pool` choice (two or more, named one by one), or `None` for any other choice.
pub fn pool_cards(settings: &Settings) -> Option<Vec<String>> {
    let (gpu, extra) = gpu_choice(settings);
    if extra.get(1).map(String::as_str) != Some("pool") || gpu == "all" {
        return None;
    }
    let cards: Vec<String> = gpu.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
    (cards.len() >= 2).then_some(cards)
}

/// Settings only Basalt's `qwen4exp` engine (Qwen4-35B-A3B, Flash-Next) takes (`data/flags.toml`,
/// `models = ["qwen4exp"]`). Basalt stops the start of a model entry that names a flag its model does not have
/// (docs/configuration/models.md, "Checks at start"), so they are left out of other models' entries.
pub const QWEN4EXP_ONLY: &[&str] = &[
    "drafter",
    "expert-profile-save",
    "expert-profile-save-every",
    "adapt-swaps",
    "peer-adapt-swaps",
];
/// Engines that run one slot and take no `max-running` (`data/flags.toml`, `except`; docs/running.md).
pub const ONE_SLOT_ARCHS: &[&str] = &["ernie55", "glm5next"];
/// The folder name Auto-tune keeps learned expert placements in (inside the app folder).
pub const EXPERT_PROFILES_DIR: &str = "expert-profiles";

/// The expert placement file for one model: `<dir>/<model id with only safe characters>.prof`. One file per model,
/// so two models (or two router entries) never read or overwrite each other's placement.
pub fn expert_profile_path(dir: &Path, model_id: &str) -> std::path::PathBuf {
    let mut name: String = model_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    name = name.trim_matches('.').to_string();
    if name.is_empty() {
        name = "model".into();
    }
    name.truncate(120);
    dir.join(format!("{name}.prof"))
}

/// How many requests the person chose to answer at once (1 to 8, default 1).
pub fn max_running(settings: &Settings) -> u32 {
    settings
        .advanced
        .get("max-running")
        .and_then(Value::as_u64)
        .map(|n| n.clamp(1, 8) as u32)
        .unwrap_or(1)
}

/// `--max-running N` for the plan, only above 1 (Basalt treats 1 as leaving it out).
pub fn max_running_args(settings: &Settings) -> Vec<String> {
    match max_running(settings) {
        1 => Vec::new(),
        n => vec!["--max-running".to_string(), n.to_string()],
    }
}

async fn plan_for_settings_with(
    req: &ConfigRequest<'_>,
    gpu: &str,
    extra: &[String],
) -> Result<(Plan, u64)> {
    let simple = &req.settings.simple;
    let kv = kv_for(simple);
    let first_ctx = requested_context(simple, req.model.max_context);
    let user_mmap = user_mmap_choice(req.settings);
    let first = run_plan_auto_with(
        req.basalt_dir,
        Path::new(&req.model.path),
        kv,
        first_ctx,
        gpu,
        user_mmap,
        extra,
        req.env,
    )
    .await?;
    let ctx = resolve_context(simple, &first, req.model.max_context);
    // Plan again at the length that goes into the config: the longest one that starts (Longest), or a shorter one
    // when the chosen length does not fit the memory left (a 12B model on a 16 GB card at Long, say).
    if ctx == first_ctx {
        return Ok((first, ctx));
    }
    // The format the first plan settled on (a model that refused the settings' one was planned with its own).
    let kv = kv_planned(simple, &first).to_string();
    let second = run_plan_auto_with(
        req.basalt_dir,
        Path::new(&req.model.path),
        &kv,
        ctx,
        gpu,
        user_mmap,
        extra,
        req.env,
    )
    .await?;
    Ok((second, ctx))
}

/// The guard rail: would these settings run on this PC?
pub async fn preview_settings(req: &ConfigRequest<'_>) -> Result<Fit> {
    let (plan, _) = plan_for_settings(req).await?;
    Ok(fit_from_plan(&plan))
}

/// Plans and builds the config for the current settings, returning it with the fit.
pub async fn generate_config(req: &ConfigRequest<'_>) -> Result<(Value, Fit)> {
    let (plan, _) = plan_for_settings(req).await?;
    let config = build_config(
        req.model,
        req.hardware,
        &plan,
        req.settings,
        req.power,
        req.server,
    )?;
    Ok((config, fit_from_plan(&plan)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn trusted_link_sites_can_be_added_and_reset_and_survive_a_stale_settings_save() {
        let dir = tempfile::tempdir().unwrap();
        assert!(get_trusted_link_sites(dir.path()).unwrap().is_empty());
        let stale = load_settings(dir.path()).unwrap();
        add_trusted_link_site(dir.path(), " HuggingFace.co ").unwrap();
        add_trusted_link_site(dir.path(), "huggingface.co").unwrap();
        assert_eq!(
            get_trusted_link_sites(dir.path()).unwrap(),
            vec!["huggingface.co"]
        );
        assert!(add_trusted_link_site(dir.path(), "a b").is_err());
        assert!(add_trusted_link_site(dir.path(), "").is_err());
        assert!(add_trusted_link_site(dir.path(), "evil.com/x").is_err());
        // The settings screen saving an older copy does not undo the list.
        save_settings(dir.path(), &stale).unwrap();
        assert_eq!(
            get_trusted_link_sites(dir.path()).unwrap(),
            vec!["huggingface.co"]
        );
        reset_trusted_link_sites(dir.path()).unwrap();
        assert!(get_trusted_link_sites(dir.path()).unwrap().is_empty());
    }

    use super::*;
    use crate::hardware::*;
    use crate::plan::parse_plan;

    const PLAN: &str = include_str!("../../../docs/reference/fixtures/basalt-plan.json");
    const GIB: u64 = 1024 * 1024 * 1024;
    const MODEL_PATH: &str = "E:\\Onyx Models\\Qwen4-35B-A3B-Basalt\\Qwen4-35B-A3B-NVFP4.basalt";

    fn hw(kind: DriveKind, os: OsFamily) -> HardwareReport {
        HardwareReport {
            os: OsInfo {
                family: os,
                name: "x".into(),
                version: "11".into(),
                arch: "x64".into(),
            },
            cpu: CpuInfo {
                name: "cpu".into(),
                cores: 8,
                threads: 16,
                avx2: true,
            },
            ram: RamInfo {
                total_bytes: 31 * GIB,
                available_bytes: 13 * GIB,
            },
            gpus: vec![GpuInfo {
                index: 0,
                name: "NVIDIA GeForce RTX 5080".into(),
                vram_mib: 16_303,
                used_mib: 2_227,
                driver: "621.47".into(),
                compute_cap: "12.0".into(),
            }],
            glibc: None,
            drives: vec![
                DriveInfo {
                    mount: "C:\\".into(),
                    label: "C".into(),
                    kind: DriveKind::Hdd,
                    total_bytes: 1,
                    free_bytes: 1,
                    speed: DriveSpeed::Slow,
                },
                DriveInfo {
                    mount: "E:\\".into(),
                    label: "E".into(),
                    kind,
                    total_bytes: 1,
                    free_bytes: 1,
                    speed: DriveSpeed::Fastest,
                },
            ],
            role: Role::Host,
            role_reason: String::new(),
            checks: vec![],
        }
    }

    fn qwen4() -> ConfigModel {
        ConfigModel {
            path: MODEL_PATH.into(),
            id: "Qwen4-35B-A3B".into(),
            max_context: 1_048_576,
            reads_images: true,
        }
    }

    fn always() -> PowerSettings {
        PowerSettings {
            idle_mode: IdleMode::Always,
            ..PowerSettings::default()
        }
    }

    fn plan() -> Plan {
        parse_plan(PLAN).unwrap()
    }

    #[test]
    fn a_model_that_refused_int8_gets_the_format_basalt_planned_with() {
        let mut p = plan();
        p.kv = "fp8".into();
        let limit = *p.largest_context.values().next().unwrap();
        p.largest_context = [("fp16".to_string(), limit), ("fp8".to_string(), limit)].into();
        let cfg = build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Windows),
            &p,
            &Settings::default(),
            &always(),
            &ServerContext::default(),
        )
        .unwrap();
        assert_eq!(cfg["models"][0]["kv"], "fp8");
        // An Advanced format the model doesn't take is left out too.
        let mut adv = Settings::default();
        adv.advanced.insert("kv".into(), json!("int8"));
        let cfg = build_config(&qwen4(), &hw(DriveKind::Nvme, OsFamily::Windows), &p, &adv, &always(), &ServerContext::default())
            .unwrap();
        assert_eq!(cfg["models"][0]["kv"], "fp8");
        // Save memory on a model that takes nvfp4 keeps it.
        let mut save = Settings::default();
        save.simple.save_memory = true;
        let mut q = plan();
        q.largest_context.insert("nvfp4".into(), limit);
        let cfg = build_config(&qwen4(), &hw(DriveKind::Nvme, OsFamily::Windows), &q, &save, &always(), &ServerContext::default())
            .unwrap();
        assert_eq!(cfg["models"][0]["kv"], "nvfp4");
        // A plan that lists int8 keeps it.
        let cfg = build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Windows),
            &plan(),
            &Settings::default(),
            &always(),
            &ServerContext::default(),
        )
        .unwrap();
        assert_eq!(cfg["models"][0]["kv"], "int8");
    }

    #[test]
    fn golden_config_for_the_reference_machine() {
        let cfg = build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Windows),
            &plan(),
            &Settings::default(),
            &always(),
            &ServerContext::default(),
        )
        .unwrap();
        let expected = json!({
            "version": 2,
            "models": [{
                "model": MODEL_PATH, "alias": "qwen4", "gpu": "0", "kv": "int8", "max-context": 131072,
                "vision": "dynamic", "ple-io": "direct", "mmap-experts": true, "checkpoint-pool-mib": 1024,
                "ram-reserve-mib": 1024
            }],
            "server": { "host": "127.0.0.1", "port": 8080 }
        });
        assert_eq!(cfg, expected);
    }

    #[test]
    fn pcs_with_24_gb_or_more_keep_a_1_gb_ram_margin_and_smaller_pcs_keep_basalts_default() {
        let config_for = |total: u64| {
            let mut h = hw(DriveKind::Nvme, OsFamily::Windows);
            h.ram.total_bytes = total;
            build_config(&qwen4(), &h, &plan(), &Settings::default(), &always(), &ServerContext::default()).unwrap()
        };
        // 32 GB (31 GB reported) and a 24 GB PC that reports a little less.
        assert_eq!(config_for(31 * GIB)["models"][0]["ram-reserve-mib"], 1024);
        assert_eq!(config_for(24 * GIB - 300 * 1024 * 1024)["models"][0]["ram-reserve-mib"], 1024);
        // 16 GB: the key isn't written, so Basalt keeps its own 2 GB margin.
        assert!(config_for(16 * GIB)["models"][0].get("ram-reserve-mib").is_none());
        assert!(config_for(22 * GIB)["models"][0].get("ram-reserve-mib").is_none());
    }

    #[test]
    fn config_validates_against_the_basalt_schema() {
        let schema: Value = serde_json::from_str(SCHEMA).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        let variants = [
            (
                Settings::default(),
                PowerSettings::default(),
                ServerContext::default(),
                OsFamily::Windows,
            ),
            (
                Settings::default(),
                PowerSettings::default(),
                ServerContext::default(),
                OsFamily::Linux,
            ),
            (
                Settings {
                    simple: SimpleSettings {
                        conversation_length: ConversationLength::Longest,
                        thinking: Thinking::Off,
                        save_memory: true,
                    },
                    ..Settings::default()
                },
                PowerSettings::default(),
                ServerContext {
                    port: 8081,
                    share_with_devices: true,
                    started_by_os: true,
                },
                OsFamily::Macos,
            ),
        ];
        for (s, p, c, os) in variants {
            let cfg = build_config(&qwen4(), &hw(DriveKind::Ssd, os), &plan(), &s, &p, &c).unwrap();
            let errors: Vec<String> = validator.iter_errors(&cfg).map(|e| e.to_string()).collect();
            assert!(errors.is_empty(), "{errors:?} in {cfg}");
        }
        // The validator really rejects unknown keys.
        assert!(!validator.is_valid(&json!({"version": 2, "models": [{"model": "x", "bogus": 1}]})));
    }

    #[test]
    fn context_follows_the_choice_and_the_plan() {
        let p = plan();
        let mut s = SimpleSettings::default();
        assert_eq!(resolve_context(&s, &p, 1_048_576), 131_072);
        s.conversation_length = ConversationLength::Standard;
        assert_eq!(resolve_context(&s, &p, 1_048_576), 32_768);
        s.conversation_length = ConversationLength::Longest;
        assert_eq!(resolve_context(&s, &p, 1_048_576), 691_200);
        s.save_memory = true;
        assert_eq!(resolve_context(&s, &p, 1_048_576), 1_048_576);
        assert_eq!(resolve_context(&s, &p, 262_144), 262_144);
        // A plan that only starts 100k tokens limits "Long" to the power of two below it.
        let mut tight = plan();
        tight.largest_context.get_mut("int8").unwrap().starts = 100_000;
        s = SimpleSettings::default();
        assert_eq!(resolve_context(&s, &tight, 1_048_576), 65_536);
        assert_eq!(pow2_floor(131_072), 131_072);
        assert_eq!(pow2_floor(131_071), 65_536);
        assert_eq!(pow2_floor(0), 0);
    }

    #[test]
    fn save_memory_uses_nvfp4() {
        let s = Settings {
            simple: SimpleSettings {
                save_memory: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let cfg = build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Windows),
            &plan(),
            &s,
            &always(),
            &ServerContext::default(),
        )
        .unwrap();
        assert_eq!(cfg["models"][0]["kv"], "nvfp4");
    }

    #[test]
    fn thinking_maps_to_reasoning_effort() {
        for (t, want) in [
            (Thinking::Off, Some("none")),
            (Thinking::Quick, Some("low")),
            (Thinking::Deep, None),
        ] {
            let s = Settings {
                simple: SimpleSettings {
                    thinking: t,
                    ..Default::default()
                },
                ..Default::default()
            };
            let cfg = build_config(
                &qwen4(),
                &hw(DriveKind::Nvme, OsFamily::Windows),
                &plan(),
                &s,
                &always(),
                &ServerContext::default(),
            )
            .unwrap();
            assert_eq!(
                cfg["models"][0]
                    .get("reasoning-effort")
                    .and_then(|v| v.as_str()),
                want
            );
        }
    }

    #[test]
    fn auto_tune_results_apply_only_to_the_model_they_were_found_for() {
        let mut s = Settings::default();
        s.tuned.insert(
            "Qwen4-35B-A3B".into(),
            BTreeMap::from([("spec".to_string(), json!(12))]),
        );
        let build = |m: &ConfigModel| {
            build_config(
                m,
                &hw(DriveKind::Nvme, OsFamily::Windows),
                &plan(),
                &s,
                &always(),
                &ServerContext::default(),
            )
            .unwrap()
        };
        assert_eq!(build(&qwen4())["models"][0]["spec"], 12);
        let mut other = qwen4();
        other.id = "Other-8B".into();
        assert!(build(&other)["models"][0].get("spec").is_none());
    }

    #[test]
    fn drive_decides_ple_io_and_text_models_skip_vision() {
        let mut m = qwen4();
        m.reads_images = false;
        let cfg = build_config(
            &m,
            &hw(DriveKind::Hdd, OsFamily::Windows),
            &plan(),
            &Settings::default(),
            &always(),
            &ServerContext::default(),
        )
        .unwrap();
        assert_eq!(cfg["models"][0]["ple-io"], "ram");
        assert!(cfg["models"][0].get("vision").is_none());
        assert_eq!(
            drive_kind_for(
                "c:/x/y.basalt",
                &hw(DriveKind::Nvme, OsFamily::Windows).drives
            ),
            Some(DriveKind::Hdd)
        );
        assert_eq!(
            drive_kind_for(
                "Z:\\x.basalt",
                &hw(DriveKind::Nvme, OsFamily::Windows).drives
            ),
            None
        );
    }

    #[test]
    fn a_plan_made_with_mmap_experts_turns_it_on_in_the_config() {
        let mut p = plan();
        p.host_available = p.host_total + 1;
        p.mmap_experts = true;
        let cfg = build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Windows),
            &p,
            &Settings::default(),
            &always(),
            &ServerContext::default(),
        )
        .unwrap();
        assert_eq!(cfg["models"][0]["mmap-experts"], json!(true));
    }

    #[test]
    fn mmap_experts_only_when_ram_is_short() {
        let mut p = plan();
        p.host_available = p.host_total + 1;
        let cfg = build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Windows),
            &p,
            &Settings::default(),
            &always(),
            &ServerContext::default(),
        )
        .unwrap();
        assert!(cfg["models"][0].get("mmap-experts").is_none());
    }

    #[test]
    fn idle_memory_uses_the_right_key_per_os() {
        let idle = PowerSettings::default();
        let win = build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Windows),
            &plan(),
            &Settings::default(),
            &idle,
            &ServerContext::default(),
        )
        .unwrap();
        assert_eq!(win["models"][0]["idle-unload"], 900);
        assert!(win["models"][0].get("idle-sleep").is_none());
        let lin = build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Linux),
            &plan(),
            &Settings::default(),
            &idle,
            &ServerContext::default(),
        )
        .unwrap();
        assert_eq!(lin["models"][0]["idle-sleep"], 900);
        assert!(lin["models"][0].get("idle-unload").is_none());
    }

    #[test]
    fn sharing_listens_on_the_network_and_os_start_is_lazy() {
        let ctx = ServerContext {
            port: 8082,
            share_with_devices: true,
            started_by_os: true,
        };
        let cfg = build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Windows),
            &plan(),
            &Settings::default(),
            &always(),
            &ctx,
        )
        .unwrap();
        assert_eq!(
            cfg["server"],
            json!({"host": "0.0.0.0", "port": 8082, "lazy": true})
        );
    }

    #[test]
    fn advanced_overrides_win_and_unknown_keys_are_refused() {
        let mut s = Settings::default();
        s.advanced.insert("kv".into(), json!("fp16"));
        s.advanced.insert("max-queue".into(), json!(8));
        let cfg = build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Windows),
            &plan(),
            &s,
            &always(),
            &ServerContext::default(),
        )
        .unwrap();
        assert_eq!(cfg["models"][0]["kv"], "fp16");
        assert_eq!(cfg["server"]["max-queue"], 8);
        s.advanced.insert("not-a-setting".into(), json!(1));
        assert!(build_config(
            &qwen4(),
            &hw(DriveKind::Nvme, OsFamily::Windows),
            &plan(),
            &s,
            &always(),
            &ServerContext::default()
        )
        .is_err());
        let dir = tempfile::tempdir().unwrap();
        assert!(save_settings(dir.path(), &s).is_err());
    }

    #[test]
    fn short_names() {
        assert_eq!(short_alias("Qwen4-35B-A3B"), "qwen4");
        assert_eq!(short_alias("Gemma-4-12B"), "gemma-4");
        assert_eq!(short_alias("Qwen3.8-27B"), "qwen3.8");
        assert_eq!(short_alias("Hy4-flash"), "hy4");
    }

    #[test]
    fn settings_round_trip_with_presets() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_settings(dir.path()).unwrap(), Settings::default());
        let mut s = Settings::default();
        s.simple.thinking = Thinking::Quick;
        s.presets.push(Preset {
            name: "Battery".into(),
            simple: SimpleSettings {
                save_memory: true,
                ..Default::default()
            },
            advanced: BTreeMap::new(),
        });
        save_settings(dir.path(), &s).unwrap();
        assert_eq!(load_settings(dir.path()).unwrap(), s);
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["simple"]["conversationLength"], "long");
    }

    #[test]
    fn built_in_presets_match_their_reserved_names_and_are_found_by_value() {
        let built = built_in_presets();
        assert_eq!(
            built.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            BUILT_IN_PRESET_NAMES
        );
        assert_eq!(preset_name_for(&Settings::default()), "Recommended");
        let mut fast = Settings {
            simple: built[2].simple,
            ..Default::default()
        };
        assert_eq!(preset_name_for(&fast), "Fastest replies");
        fast.advanced.insert("kv".into(), Value::from("fp16"));
        assert_eq!(preset_name_for(&fast), "Custom");
        let saved = add_preset(&fast, "Mine").unwrap();
        assert_eq!(preset_name_for(&saved), "Mine");
    }

    #[test]
    fn preset_create_delete_and_name_rules() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.advanced.insert("kv".into(), Value::from("fp16"));
        let a = add_preset(&s, "  Night mode ").unwrap();
        assert_eq!(a.presets[0].name, "Night mode");
        assert_eq!(a.presets[0].advanced["kv"], "fp16");
        save_settings(dir.path(), &a).unwrap();
        assert_eq!(load_settings(dir.path()).unwrap().presets.len(), 1);
        // Unique (ignoring capitals), not built-in, 1 to 40 characters.
        assert!(add_preset(&a, "night MODE").is_err());
        assert!(add_preset(&a, "recommended").is_err());
        assert!(add_preset(&a, "   ").is_err());
        assert!(add_preset(&a, &"x".repeat(41)).is_err());
        assert!(add_preset(&a, &"x".repeat(40)).is_ok());
        // Saving refuses bad names that skipped the helper.
        let mut bad = a.clone();
        bad.presets.push(bad.presets[0].clone());
        assert!(save_settings(dir.path(), &bad).is_err());
        // Delete, and undo is just saving the earlier settings again.
        let gone = remove_preset(&a, "Night mode");
        save_settings(dir.path(), &gone).unwrap();
        assert!(load_settings(dir.path()).unwrap().presets.is_empty());
        save_settings(dir.path(), &a).unwrap();
        assert_eq!(
            load_settings(dir.path()).unwrap().presets[0].name,
            "Night mode"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn preview_and_generate_use_basalt_plan() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        let exe = dir.path().join("bin").join(crate::release::basalt_exe());
        std::fs::write(&exe, format!("#!/bin/sh\ncat <<'EOF'\n{PLAN}\nEOF\n")).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let hardware = hw(DriveKind::Nvme, OsFamily::Windows);
        let model = qwen4();
        let settings = Settings {
            simple: SimpleSettings {
                conversation_length: ConversationLength::Longest,
                ..Default::default()
            },
            ..Default::default()
        };
        let power = always();
        let server = ServerContext::default();
        let req = ConfigRequest {
            basalt_dir: dir.path(),
            env: &[],
            model: &model,
            hardware: &hardware,
            settings: &settings,
            power: &power,
            server: &server,
        };
        let fit = preview_settings(&req).await.unwrap();
        assert_eq!(fit.badge, crate::plan::FitBadge::RamHelp);
        let (cfg, _) = generate_config(&req).await.unwrap();
        assert_eq!(cfg["models"][0]["max-context"], 691_200);
    }

    #[test]
    fn auto_tune_settings_never_stop_another_models_start() {
        // What Auto-tune keeps on a Qwen4 PC: settings only Basalt's qwen4exp engine takes.
        let mut s = Settings::default();
        let profiles = std::path::Path::new("/onyx").join(EXPERT_PROFILES_DIR);
        s.advanced.insert("drafter".into(), json!("dflash2"));
        s.advanced.insert(
            "expert-profile-save".into(),
            json!(expert_profile_path(&profiles, "Qwen4-35B-A3B").display().to_string()),
        );
        s.advanced.insert("max-running".into(), json!(2));
        s.advanced.insert("spec".into(), json!(4));
        validate_advanced(&s.advanced).unwrap();
        let hw = hw(DriveKind::Nvme, OsFamily::Windows);
        let q = build_config(&qwen4(), &hw, &plan(), &s, &always(), &ServerContext::default()).unwrap();
        let e = &q["models"][0];
        assert_eq!(e["drafter"], json!("dflash2"));
        assert_eq!(e["max-running"], json!(2));
        // Another model of the same engine gets its own placement file, never the first one's.
        let mut other = qwen4();
        other.id = "Qwen3.8-Flash-Next".into();
        let f = build_config(&other, &hw, &plan(), &s, &always(), &ServerContext::default()).unwrap();
        assert_ne!(f["models"][0]["expert-profile-save"], e["expert-profile-save"]);
        assert!(f["models"][0]["expert-profile-save"].as_str().unwrap().ends_with("Qwen3.8-Flash-Next.prof"));
        // A Gemma or GLM entry naming a flag its engine lacks would be refused by Basalt: those keys are left out.
        for (arch, keeps_slots) in [("gemma4", true), ("glm5next", false)] {
            let mut p = plan();
            p.arch = arch.into();
            let g = build_config(&qwen4(), &hw, &p, &s, &always(), &ServerContext::default()).unwrap();
            let g = &g["models"][0];
            for k in QWEN4EXP_ONLY {
                assert!(g.get(*k).is_none(), "{arch}: {k}");
            }
            assert_eq!(g.get("max-running").is_some(), keeps_slots, "{arch}");
            assert_eq!(g["spec"], json!(4));
        }
        // A model id can't climb out of the profiles folder.
        let p = expert_profile_path(&profiles, "../../etc/x");
        assert_eq!(p.parent().unwrap(), profiles);
    }

    #[test]
    fn a_single_model_goes_on_the_first_usable_card_not_always_card_zero() {
        let mut h = hw(DriveKind::Nvme, OsFamily::Windows);
        let mut old = h.gpus[0].clone();
        old.index = 0;
        old.compute_cap = "8.9".into();
        h.gpus[0].index = 1;
        h.gpus.insert(0, old);
        assert_eq!(first_card(&h), "1");
        let cfg = build_config(&qwen4(), &h, &plan(), &Settings::default(), &always(), &ServerContext::default()).unwrap();
        assert_eq!(cfg["models"][0]["gpu"], "1");
        let mut s = Settings::default();
        s.advanced.insert("gpu".into(), json!("0"));
        let cfg = build_config(&qwen4(), &h, &plan(), &s, &always(), &ServerContext::default()).unwrap();
        assert_eq!(cfg["models"][0]["gpu"], "0");
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn a_pool_start_refuses_when_a_smaller_card_cannot_hold_the_model() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        let tight = PLAN.replace("\"verdict\": \"ram\"", "\"verdict\": \"no\"");
        assert_ne!(tight, PLAN, "fixture verdict text changed");
        std::fs::write(dir.path().join("fits.json"), PLAN).unwrap();
        std::fs::write(dir.path().join("no.json"), tight).unwrap();
        let exe = dir.path().join("bin").join(crate::release::basalt_exe());
        let d = dir.path().display();
        // Card 1 is the small one.
        std::fs::write(
            &exe,
            format!("#!/bin/sh\ncase \" $* \" in *\" --gpu 1 \"*) cat {d}/no.json;; *) cat {d}/fits.json;; esac\n"),
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let hardware = hw(DriveKind::Nvme, OsFamily::Windows);
        let model = qwen4();
        let mut settings = Settings::default();
        settings.advanced.insert("gpu".into(), json!("0,1"));
        settings.advanced.insert("gpu-mode".into(), json!("pool"));
        let power = always();
        let server = ServerContext::default();
        let req = ConfigRequest {
            basalt_dir: dir.path(),
            env: &[],
            model: &model,
            hardware: &hardware,
            settings: &settings,
            power: &power,
            server: &server,
        };
        let (_, fit) = generate_config(&req).await.unwrap();
        assert_eq!(fit.badge, crate::plan::FitBadge::WontRun);
        // Only the first card (which fits) used to be checked.
        let mut other = settings.clone();
        other.advanced.insert("gpu".into(), json!("0,2"));
        let req = ConfigRequest { settings: &other, ..req };
        let (_, fit) = generate_config(&req).await.unwrap();
        assert_ne!(fit.badge, crate::plan::FitBadge::WontRun);
    }

    #[test]
    fn a_pool_is_planned_as_one_card() {
        let mut s = Settings::default();
        s.advanced.insert("gpu".into(), json!("1,2"));
        s.advanced.insert("gpu-mode".into(), json!("pool"));
        // The settings screen still shows the pool…
        assert_eq!(gpu_choice(&s), ("1,2".to_string(), vec!["--gpu-mode".to_string(), "pool".to_string()]));
        // …but Basalt's engine planner takes only peer, split and tensor: one replica on its first card.
        assert_eq!(planned_gpu(&s), ("1".to_string(), vec![]));
        s.advanced.insert("gpu-mode".into(), json!("peer"));
        assert_eq!(planned_gpu(&s), gpu_choice(&s));
    }

    #[test]
    fn several_cards_and_requests_at_once_are_written_to_the_config_and_the_plan() {
        let mut s = Settings::default();
        s.advanced.insert("gpu".into(), json!("0,1"));
        s.advanced.insert("gpu-mode".into(), json!("peer"));
        s.advanced.insert("max-running".into(), json!(3));
        validate_advanced(&s.advanced).unwrap();
        let cfg = build_config(&qwen4(), &hw(DriveKind::Nvme, OsFamily::Windows), &plan(), &s, &always(), &ServerContext::default()).unwrap();
        let e = &cfg["models"][0];
        assert_eq!((e["gpu"].clone(), e["gpu-mode"].clone(), e["max-running"].clone()), (json!("0,1"), json!("peer"), json!(3)));
        let (gpu, mut extra) = gpu_choice(&s);
        extra.extend(max_running_args(&s));
        assert_eq!(gpu, "0,1");
        assert_eq!(extra, ["--gpu-mode", "peer", "--max-running", "3"]);
        // Defaults: one card, one request at a time, nothing extra.
        let d = Settings::default();
        assert_eq!(gpu_choice(&d), ("0".to_string(), vec![]));
        assert_eq!(max_running(&d), 1);
        assert!(max_running_args(&d).is_empty());
        // A mode without several cards is dropped (Basalt would refuse it).
        let mut one = Settings::default();
        one.advanced.insert("gpu-mode".into(), json!("peer"));
        let cfg = build_config(&qwen4(), &hw(DriveKind::Nvme, OsFamily::Windows), &plan(), &one, &always(), &ServerContext::default()).unwrap();
        assert!(cfg["models"][0].get("gpu-mode").is_none());
    }

    #[test]
    fn short_memory_picks_standard_length_and_save_memory_unless_chosen_by_hand() {
        let mut hw = hw(DriveKind::Nvme, OsFamily::Windows);
        hw.ram.available_bytes = 2 * GIB;
        let fresh = Settings::default();
        let a = memory_advice(&fresh, &hw).unwrap();
        assert!(a.applied && a.message.starts_with("Only about 2 GB of memory is free right now"));
        let eff = effective_settings(&fresh, &hw);
        assert_eq!(eff.simple.conversation_length, ConversationLength::Standard);
        assert!(eff.simple.save_memory);
        assert_eq!(eff.simple.thinking, fresh.simple.thinking, "thinking is left alone");
        // A choice made by hand is never overridden (flag set, or values that differ from the starting ones).
        let mut by_hand = fresh.clone();
        by_hand.simple_by_hand = true;
        assert!(!memory_advice(&by_hand, &hw).unwrap().applied);
        assert_eq!(effective_settings(&by_hand, &hw).simple, by_hand.simple);
        let mut changed = fresh.clone();
        changed.simple.thinking = Thinking::Quick;
        assert_eq!(effective_settings(&changed, &hw).simple, changed.simple);
        // Plenty of free memory: nothing changes.
        hw.ram.available_bytes = 13 * GIB;
        assert!(memory_advice(&fresh, &hw).is_none());
        assert_eq!(effective_settings(&fresh, &hw), fresh);
    }

}

#[cfg(test)]
mod memory_advice_while_running_tests {
    use super::ai_holds_memory;
    use crate::server::ServerState;

    #[test]
    fn advice_is_skipped_only_while_the_ai_holds_memory() {
        for s in [ServerState::Starting, ServerState::Running] {
            assert!(ai_holds_memory(s));
        }
        for s in [ServerState::Stopped, ServerState::Asleep, ServerState::Crashed, ServerState::External] {
            assert!(!ai_holds_memory(s));
        }
    }
}
