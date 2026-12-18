//! P39: several models ready at once, through Basalt's router.
//!
//! One config (v2) can list several models (`models`) and a server-wide `max-loaded-models`. Basalt answers a
//! request for a loaded model at once; a request for another model loads it, first ending the models on its
//! cards and, with the count full, the least recently used idle one. **Two loaded models never share a card**
//! (docs/reference/basalt/configuration.md), so how many can be *ready together* is the number of graphics cards.
//! The memory planner (`--gpu-plan`) is asked about every chosen model on its own card; this module turns those
//! answers into a plain verdict: which models stay ready, which sleep and why. The default stays one model.

use crate::autoconfig::{
    build_entry, build_server, plan_for_settings_on, ConfigModel, ConfigRequest, ServerContext,
    Settings,
};
use crate::error::{OnyxError, Result};
use crate::hardware::{HardwareReport, OsFamily};
use crate::plan::{FitBadge, Plan};
use crate::store::{load_json, save_json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

/// The most models one router config holds (keeps the plan check short and the picker readable).
pub const MAX_ROUTER_MODELS: usize = 6;

/// "Keep more than one model ready" in Settings › Advanced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RouterSettings {
    pub enabled: bool,
    /// Model ids (as in the Models screen), in the order the person ticked them. The first is the one the AI
    /// starts with.
    pub models: Vec<String>,
    /// What the planner said the last time the choice was checked or the AI started.
    pub plan: Option<RouterPlan>,
}

fn file(app: &Path) -> std::path::PathBuf {
    app.join("config").join("router.json")
}

/// Reads the saved choice (off by default: one model).
pub fn load_router(app: &Path) -> RouterSettings {
    load_json(&file(app)).unwrap_or_default()
}

/// Remembers the planner's latest verdict (what the model picker reads to know which models are ready).
pub fn remember_plan(app: &Path, plan: &RouterPlan) -> Result<()> {
    let mut s = load_router(app);
    s.plan = Some(plan.clone());
    save_json(&file(app), &s)
}

/// Whether the saved plan keeps both models loaded at once, each on its own graphics card. `a` and `b` are the
/// names chats ask for (a router entry's alias, or its model id).
pub fn both_ready_on_separate_cards(app: &Path, a: &str, b: &str) -> bool {
    let s = load_router(app);
    let (true, Some(plan)) = (s.enabled, s.plan) else { return false };
    let find = |name: &str| {
        (!name.is_empty())
            .then(|| plan.ready.iter().find(|m| m.alias == name || m.id == name))
            .flatten()
            .map(|m| m.gpu)
    };
    matches!((find(a), find(b)), (Some(x), Some(y)) if x != y)
}

/// Saves the choice after checking it.
pub fn save_router(app: &Path, settings: &RouterSettings) -> Result<()> {
    validate_choice(settings)?;
    save_json(&file(app), settings)
}

/// Basalt parks a model only if 8 GiB of RAM is still free once its state is held (docs/configuration/models.md).
pub const PARK_FREE_FLOOR: u64 = 8 * 1024 * 1024 * 1024;

/// A choice that is switched on needs 2 to [`MAX_ROUTER_MODELS`] different models.
pub fn validate_choice(s: &RouterSettings) -> Result<()> {
    let distinct: BTreeSet<&String> = s.models.iter().collect();
    if distinct.len() != s.models.len() {
        return Err(OnyxError::Invalid(
            "Each model can only be picked once.".into(),
        ));
    }
    if s.models.len() > MAX_ROUTER_MODELS {
        return Err(OnyxError::Invalid(format!(
            "Pick at most {MAX_ROUTER_MODELS} models."
        )));
    }
    if s.enabled && s.models.len() < 2 {
        return Err(OnyxError::Invalid(
            "Pick at least two models to keep ready, or switch this off to use one model.".into(),
        ));
    }
    Ok(())
}

/// What the planner needs to know about one chosen model.
#[derive(Debug, Clone)]
pub struct RouterInput {
    pub id: String,
    pub name: String,
    pub alias: String,
    /// The planner's verdict for this model alone on a card.
    pub badge: FitBadge,
    /// What it would hold in RAM while parked, as Basalt counts it (its process and the graphics-card state the
    /// driver moves into RAM; docs/configuration/models.md "Parking models in RAM"), not the size of its file.
    pub held_bytes: u64,
}

/// A model that stays loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterMember {
    pub id: String,
    pub name: String,
    /// The name Basalt reports for it (what chats ask for).
    pub alias: String,
    /// The graphics card it lives on.
    pub gpu: usize,
}

/// A model that is in the config but sleeps until it is asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterSleeper {
    pub id: String,
    pub name: String,
    pub alias: String,
    /// In plain words, why it sleeps and what waking it takes.
    pub why: String,
    /// Waits in RAM (wakes fast); false when it loads from the drive.
    pub parked_in_ram: bool,
    /// False when the planner says the model can't run on this PC at all: it is left out of the config.
    pub can_run: bool,
}

/// The planner's verdict on the whole choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterPlan {
    /// True when every model stays loaded together.
    pub fits_together: bool,
    pub ready: Vec<RouterMember>,
    pub sleeping: Vec<RouterSleeper>,
    /// `max-loaded-models` written to the config.
    pub max_loaded: usize,
    /// Written as `model-cache-mib` (Linux only): RAM kept for sleeping models.
    pub park_mib: u64,
    /// One or two plain sentences for the screen.
    pub message: String,
}

impl RouterPlan {
    /// The members in config order: ready first (each on its own card), then the sleepers that can run.
    pub fn config_order(&self) -> Vec<(&str, usize)> {
        self.ready
            .iter()
            .map(|m| (m.id.as_str(), m.gpu))
            .chain(
                self.sleeping
                    .iter()
                    .filter(|s| s.can_run)
                    // A sleeper loads on the first ready model's card (a card Basalt can run on), ending what is there.
                    .map(|s| (s.id.as_str(), self.ready.first().map_or(0, |r| r.gpu))),
            )
            .collect()
    }
}

/// Aliases that are unique (two models with the same short name get `-2`, `-3`).
pub fn unique_aliases(aliases: &[String]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for a in aliases {
        let mut candidate = a.clone();
        let mut n = 2;
        while seen.contains(&candidate) {
            candidate = format!("{a}-{n}");
            n += 1;
        }
        seen.push(candidate);
    }
    seen
}

/// Turns the per-model verdicts into the router plan.
///
/// - A model that won't run alone on a card can't be kept at all.
/// - Models that can run are kept ready in the order picked, one per graphics card ("two loaded models never
///   share a card"); the rest sleep and wake when asked, ending the least recently used one.
/// - On Linux, a sleeper waits in RAM while Basalt would park it: what it holds fits and [`PARK_FREE_FLOOR`] of RAM
///   is still free once it is held. Otherwise it loads from the drive.
pub fn plan_router(
    inputs: &[RouterInput],
    cards: usize,
    linux: bool,
    ram_available: u64,
) -> RouterPlan {
    let cards = cards.max(1);
    let mut ready = Vec::new();
    let mut sleeping = Vec::new();
    let mut ram_left = ram_available;
    let mut park = 0u64;
    for i in inputs {
        if i.badge == FitBadge::WontRun {
            sleeping.push(RouterSleeper {
                id: i.id.clone(),
                name: i.name.clone(),
                alias: i.alias.clone(),
                why: format!(
                    "{} is too big for this PC, so it can't be kept ready at all.",
                    i.name
                ),
                parked_in_ram: false,
                can_run: false,
            });
        } else if ready.len() < cards {
            ready.push(RouterMember {
                id: i.id.clone(),
                name: i.name.clone(),
                alias: i.alias.clone(),
                gpu: ready.len(),
            });
        } else {
            let parked = linux && ram_left.saturating_sub(i.held_bytes) >= PARK_FREE_FLOOR;
            if parked {
                ram_left -= i.held_bytes;
                park += i.held_bytes;
            }
            sleeping.push(RouterSleeper {
                id: i.id.clone(),
                name: i.name.clone(),
                alias: i.alias.clone(),
                why: if parked {
                    format!("{} sleeps in RAM and wakes in a few seconds when you pick it; another model then goes to sleep.", i.name)
                } else {
                    format!("{} sleeps on the drive and loads when you pick it (a little longer); another model then goes to sleep.", i.name)
                },
                parked_in_ram: parked,
                can_run: true,
            });
        }
    }
    let fits_together = sleeping.is_empty() && !ready.is_empty();
    let names = |v: Vec<&str>| v.join(", ");
    let message = if fits_together {
        format!(
            "All {} fit together: each stays loaded on its own graphics card.",
            ready.len()
        )
    } else if sleeping.iter().all(|s| !s.can_run) && !sleeping.is_empty() {
        "None of the extra models can run on this PC.".to_string()
    } else {
        let sleepers: Vec<&str> = sleeping.iter().map(|s| s.name.as_str()).collect();
        format!(
            "Only {} can stay loaded together ({}). Two loaded models never share a graphics card, so {} sleep{} until you pick {}.",
            ready.len(),
            names(ready.iter().map(|r| r.name.as_str()).collect()),
            names(sleepers.clone()),
            if sleepers.len() == 1 { "s" } else { "" },
            if sleepers.len() == 1 { "it" } else { "one" }
        )
    };
    RouterPlan {
        fits_together,
        max_loaded: ready.len().max(1),
        park_mib: park / (1024 * 1024),
        ready,
        sleeping,
        message,
    }
}

/// Asks Basalt's memory planner about every model (each alone, on its own card) and builds the verdict.
pub async fn plan_for_models(
    req_base: &ConfigRequest<'_>,
    models: &[(ConfigModel, String)],
) -> Result<(RouterPlan, Vec<Plan>)> {
    let card_ids = router_cards(req_base.hardware);
    let cards = card_ids.len();
    let aliases = unique_aliases(
        &models
            .iter()
            .map(|(m, _)| crate::autoconfig::short_alias(&m.id))
            .collect::<Vec<_>>(),
    );
    let mut inputs = Vec::new();
    let mut plans = Vec::new();
    for (n, (m, name)) in models.iter().enumerate() {
        let req = ConfigRequest {
            model: m,
            ..*req_base
        };
        // The card this model would get if it stays ready; models beyond the cards are planned on card 0.
        let gpu = card_ids[if n < cards { n } else { 0 }];
        let (plan, _) = plan_for_settings_on(&req, &gpu.to_string()).await?;
        // What parking would keep in RAM: the model's RAM side (the plan's `host.total`) plus the card's contents
        // that the driver moves there (model, workspace and conversation on the card).
        let held_bytes = plan.host_total
            + plan.split.as_ref().map_or(0, |s| s.gpu_model + s.conversation);
        inputs.push(RouterInput {
            id: m.id.clone(),
            name: name.clone(),
            alias: aliases[n].clone(),
            badge: crate::plan::fit_from_plan(&plan).badge,
            held_bytes,
        });
        plans.push(plan);
    }
    let linux = req_base.hardware.os.family == OsFamily::Linux;
    let mut plan = plan_router(&inputs, cards, linux, req_base.hardware.ram.available_bytes);
    place_on_cards(&mut plan, &card_ids);
    Ok((plan, plans))
}

/// The cards a model can be loaded on, as `nvidia-smi` numbers them: the ones Basalt runs on (a Blackwell main
/// card, docs/configuration/gpus.md). An older card in the same PC is skipped, never given a model. Card 0 when none
/// is recognised (the single-model default).
pub fn router_cards(hardware: &HardwareReport) -> Vec<usize> {
    let ids: Vec<usize> = crate::hardware::assess_gpus(&hardware.gpus, &hardware.os.arch)
        .cards
        .iter()
        .filter(|c| c.supported)
        .map(|c| c.index as usize)
        .collect();
    if ids.is_empty() {
        vec![0]
    } else {
        ids
    }
}

/// Turns the ready models' places (1st, 2nd … usable card) into the card numbers Basalt's `gpu` takes.
pub fn place_on_cards(plan: &mut RouterPlan, card_ids: &[usize]) {
    for m in &mut plan.ready {
        if let Some(id) = card_ids.get(m.gpu) {
            m.gpu = *id;
        }
    }
}

/// Plans the chosen models and writes the router config for them. `primary` is the model the AI was asked to start
/// with (it goes first); `extras` are the other chosen models. Returns the config, the planner's verdict for the
/// whole choice and the fit of the primary model alone.
pub async fn generate_router_config(
    req: &ConfigRequest<'_>,
    primary_name: &str,
    extras: &[(ConfigModel, String)],
) -> Result<(Value, crate::plan::Fit, RouterPlan)> {
    let mut all = vec![(req.model.clone(), primary_name.to_string())];
    all.extend(extras.iter().cloned());
    let (plan, plans) = plan_for_models(req, &all).await?;
    let members: Vec<(ConfigModel, Plan, usize)> = plan
        .config_order()
        .into_iter()
        .filter_map(|(id, gpu)| {
            let i = all.iter().position(|(m, _)| m.id == id)?;
            Some((all[i].0.clone(), plans[i].clone(), gpu))
        })
        .collect();
    let config = build_router_config(
        &members,
        &plan,
        req.hardware,
        req.settings,
        req.power,
        req.server,
    )?;
    Ok((config, crate::plan::fit_from_plan(&plans[0]), plan))
}

/// Writes the router config (v2): one entry per model that can run, each ready model on its own card, the
/// server shared. `members` are the models and their plans in the order of [`RouterPlan::config_order`].
pub fn build_router_config(
    members: &[(ConfigModel, Plan, usize)],
    plan: &RouterPlan,
    hardware: &HardwareReport,
    settings: &Settings,
    power: &crate::power::PowerSettings,
    ctx: &ServerContext,
) -> Result<Value> {
    crate::autoconfig::validate_advanced(&settings.advanced)?;
    let aliases = unique_aliases(
        &members
            .iter()
            .map(|(m, _, _)| crate::autoconfig::short_alias(&m.id))
            .collect::<Vec<_>>(),
    );
    let entries: Vec<Value> = members
        .iter()
        .zip(aliases)
        .map(|((m, p, gpu), alias)| {
            let mut e = build_entry(m, hardware, p, settings, power, &gpu.to_string());
            // Each ready model has a card of its own, so "use all graphics cards" doesn't apply here.
            e.insert("gpu".into(), json!(gpu.to_string()));
            e.remove("gpu-mode");
            e.remove("gpu-share");
            e.insert("alias".into(), json!(alias));
            Value::Object(e)
        })
        .collect();
    let mut server = build_server(settings, ctx);
    if plan.max_loaded > 1 {
        server.insert("max-loaded-models".into(), json!(plan.max_loaded));
    }
    if plan.park_mib > 0 && hardware.os.family == OsFamily::Linux {
        server.insert("model-cache-mib".into(), json!(plan.park_mib));
    }
    let config = json!({ "version": 2, "models": entries, "server": Value::Object(server) });
    validate_router_config(&config, plan, hardware.gpus.len().max(1))?;
    Ok(config)
}

/// Checks a router config against the planner's verdict before Basalt sees it: every entry names a model file and
/// a different alias, the ready models are on different cards (two loaded models never share one), and
/// `max-loaded-models` is exactly the number the planner said fits.
pub fn validate_router_config(config: &Value, plan: &RouterPlan, cards: usize) -> Result<()> {
    let bad = |m: &str| {
        Err(OnyxError::Invalid(format!(
            "The model settings aren't consistent: {m}"
        )))
    };
    let Some(models) = config["models"].as_array().filter(|m| !m.is_empty()) else {
        return bad("no models");
    };
    if config["version"] != 2 {
        return bad("not a version 2 config");
    }
    let mut aliases = BTreeSet::new();
    for m in models {
        let alias = m["alias"].as_str().unwrap_or_default();
        if m["model"].as_str().is_none_or(str::is_empty)
            || alias.is_empty()
            || !aliases.insert(alias)
        {
            return bad("every model needs its own file and name");
        }
    }
    let ready = plan.ready.len().min(models.len());
    let mut cards_used = BTreeSet::new();
    for m in models.iter().take(ready) {
        let gpu: usize = m["gpu"]
            .as_str()
            .and_then(|g| g.parse().ok())
            .unwrap_or(usize::MAX);
        if gpu >= cards || !cards_used.insert(gpu) {
            return bad("two models that stay loaded would share a graphics card");
        }
    }
    let max_loaded = config["server"]["max-loaded-models"].as_u64().unwrap_or(1) as usize;
    if max_loaded != plan.max_loaded.max(1) || max_loaded > cards {
        return bad("the number of models kept loaded doesn't match what the memory check allows");
    }
    if models.len() > MAX_ROUTER_MODELS {
        return bad("too many models");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
