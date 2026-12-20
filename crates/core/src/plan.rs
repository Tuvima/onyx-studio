//! P7: will this model fit? Reads Basalt's memory plan (`--gpu-plan`) for downloaded models and
//! estimates from file size for models not downloaded yet.

use crate::error::{OnyxError, Result};
use crate::release::basalt_exe;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// How well a model runs on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FitBadge {
    /// Lives entirely in graphics memory.
    FitsGpu,
    /// Runs, with help from system memory.
    RamHelp,
    /// Too big for this PC.
    WontRun,
}

/// The largest context a KV type starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextLimit {
    pub starts: u64,
    pub fits: u64,
}

/// Fit verdict for a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fit {
    pub badge: FitBadge,
    /// True when guessed from the file size (the model isn't downloaded yet).
    pub estimate: bool,
    /// Plain-English explanation.
    pub why: String,
    /// Largest context by KV type (`fp16`, `int8`, ...). Empty for estimates.
    pub largest_context: BTreeMap<String, ContextLimit>,
    /// How the chosen settings share graphics memory and RAM. None for estimates.
    #[serde(default)]
    pub split: Option<MemorySplit>,
    /// 0.9.1: for a model that needs more than the graphics card, the rest is read from the SSD rather than kept in
    /// RAM (the Models list then says "Graphics card + SSD").
    #[serde(default)]
    pub from_ssd: bool,
}

/// How the settings split memory (all in bytes). The four parts add up to `total()`:
/// the graphics card's memory (`gpu_model + conversation + free`) plus the part of the model kept in RAM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySplit {
    /// Model parts, working space and the engine's own needs on the graphics card.
    pub gpu_model: u64,
    /// Model parts that are kept in RAM instead of on the card.
    pub ram_model: u64,
    /// Memory for the conversation so far (the KV cache) on the card.
    pub conversation: u64,
    /// Graphics memory left over.
    pub free: u64,
    /// Plain-words sentence for the screen.
    pub sentence: String,
    /// P28: the "RAM" part is really read from the drive (`--mmap-experts`), so screens say "SSD", not "RAM".
    #[serde(default)]
    pub from_ssd: bool,
}

impl MemorySplit {
    /// The four parts together.
    pub fn total(&self) -> u64 {
        self.gpu_model + self.ram_model + self.conversation + self.free
    }

    /// Builds the split (and its sentence) from the parts.
    pub fn new(gpu_model: u64, ram_model: u64, conversation: u64, free: u64) -> Self {
        let mut s = MemorySplit {
            gpu_model,
            ram_model,
            conversation,
            free,
            sentence: String::new(),
            from_ssd: false,
        };
        s.sentence = s.describe();
        s
    }

    /// Marks the off-card part as read from the SSD (experts memory-mapped) and rewrites the sentence.
    pub fn read_from_ssd(mut self) -> Self {
        self.from_ssd = true;
        self.sentence = self.describe();
        self
    }

    fn describe(&self) -> String {
        let gb = |b: u64| format!("{:.1} GB", b as f64 / 1e9);
        let card = self.gpu_model + self.conversation + self.free;
        let mut text = format!(
            "On your {} graphics card the model uses {} and the conversation memory {}, leaving {} free.",
            gb(card),
            gb(self.gpu_model),
            gb(self.conversation),
            gb(self.free)
        );
        if self.ram_model > 0 && self.from_ssd {
            text.push_str(&format!(
                " Another {} of the model is read from your SSD.",
                gb(self.ram_model)
            ));
        } else if self.ram_model > 0 {
            text.push_str(&format!(
                " Another {} of the model sits in RAM.",
                gb(self.ram_model)
            ));
        } else {
            text.push_str(" The whole model fits on the card.");
        }
        text
    }
}

/// What Basalt's `--gpu-plan` says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub verdict: Verdict,
    pub why: String,
    pub kv: String,
    pub context: u64,
    pub largest_context: BTreeMap<String, ContextLimit>,
    /// Bytes the host (RAM) side needs in total.
    pub host_total: u64,
    /// Bytes of RAM available.
    pub host_available: u64,
    pub warning: String,
    /// Graphics memory other programs held when Basalt checked (the desktop, browsers, games, overlays).
    #[serde(default)]
    pub others_on_card: u64,
    /// The memory split, when Basalt listed its graphics cards.
    #[serde(default)]
    pub split: Option<MemorySplit>,
    /// The plan was made with `--mmap-experts` (experts read from the drive instead of copied to RAM).
    #[serde(default)]
    pub mmap_experts: bool,
    /// Basalt's own name for the model's engine (`arch` in the plan), for example `qwen4exp`.
    #[serde(default)]
    pub arch: String,
}

/// Basalt's own verdict words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Fits,
    Ram,
    No,
}

#[derive(Debug, Deserialize, Default)]
struct RawPlan {
    #[serde(default)]
    arch: String,
    #[serde(default)]
    error: String,
    #[serde(default)]
    warning: String,
    memory: Option<RawMemory>,
}

#[derive(Debug, Deserialize)]
struct RawMemory {
    #[serde(default)]
    kv: String,
    #[serde(default)]
    context: u64,
    verdict: String,
    #[serde(default)]
    why: String,
    host: Option<RawHost>,
    experts: Option<RawExperts>,
    #[serde(default)]
    cards: Vec<RawCard>,
    #[serde(default)]
    largest_context: BTreeMap<String, RawLimit>,
}

#[derive(Debug, Deserialize, Default)]
struct RawExperts {
    #[serde(default)]
    bytes: u64,
}

#[derive(Debug, Deserialize, Default)]
struct RawCardKv {
    #[serde(default)]
    bytes: u64,
}

#[derive(Debug, Deserialize)]
struct RawCard {
    #[serde(default)]
    total: u64,
    /// Graphics memory free before the model, so what other programs hold is `total - free`.
    #[serde(default)]
    free: u64,
    #[serde(default)]
    weights: u64,
    #[serde(default)]
    kv: RawCardKv,
    #[serde(default)]
    workspace: u64,
    #[serde(default)]
    runtime: u64,
    #[serde(default)]
    vision: u64,
    #[serde(default)]
    experts: RawExperts,
}

#[derive(Debug, Deserialize)]
struct RawHost {
    #[serde(default)]
    total: u64,
    #[serde(default)]
    available: u64,
}

#[derive(Debug, Deserialize)]
struct RawLimit {
    #[serde(default)]
    starts: u64,
    #[serde(default)]
    fits: u64,
}

/// Parses the JSON that `basalt --gpu-plan` prints.
pub fn parse_plan(json: &str) -> Result<Plan> {
    let raw: RawPlan = serde_json::from_str(json.trim())?;
    let Some(mem) = raw.memory else {
        let why = if raw.error.is_empty() {
            "Basalt didn't say whether this model fits.".to_string()
        } else {
            raw.error
        };
        return Err(OnyxError::Tool(why));
    };
    let verdict = match mem.verdict.as_str() {
        "fits" => Verdict::Fits,
        "ram" => Verdict::Ram,
        _ => Verdict::No,
    };
    let split = split_from_cards(
        &mem.cards,
        mem.experts.as_ref().map(|e| e.bytes).unwrap_or(0),
    );
    let others_on_card = mem
        .cards
        .iter()
        .filter(|c| c.total > 0)
        .map(|c| c.total.saturating_sub(c.free))
        .sum();
    let host = mem.host.unwrap_or(RawHost {
        total: 0,
        available: 0,
    });
    Ok(Plan {
        verdict,
        why: mem.why,
        kv: mem.kv,
        context: mem.context,
        largest_context: mem
            .largest_context
            .into_iter()
            .map(|(k, v)| {
                (
                    k,
                    ContextLimit {
                        starts: v.starts,
                        fits: v.fits,
                    },
                )
            })
            .collect(),
        host_total: host.total,
        host_available: host.available,
        warning: raw.warning,
        split,
        mmap_experts: false,
        arch: raw.arch,
        others_on_card,
    })
}

/// Adds up the cards: the model and working space on the card, the conversation memory, what is free, and the
/// experts (model parts) that are not on any card and so live in RAM.
fn split_from_cards(cards: &[RawCard], all_experts: u64) -> Option<MemorySplit> {
    if cards.is_empty() {
        return None;
    }
    let total: u64 = cards.iter().map(|c| c.total).sum();
    let on_card_experts: u64 = cards.iter().map(|c| c.experts.bytes).sum();
    let conversation: u64 = cards.iter().map(|c| c.kv.bytes).sum();
    let gpu_model: u64 = cards
        .iter()
        .map(|c| c.weights + c.experts.bytes + c.vision + c.workspace + c.runtime)
        .sum();
    // Never let the parts exceed the card: whatever does not fit shows as a full card.
    let gpu_model = gpu_model.min(total.saturating_sub(conversation));
    let free = total.saturating_sub(gpu_model + conversation);
    let ram_model = all_experts.saturating_sub(on_card_experts);
    Some(MemorySplit::new(gpu_model, ram_model, conversation, free))
}

/// Turns a plan into the badge the screens show.
pub fn fit_from_plan(plan: &Plan) -> Fit {
    let (badge, base) = match plan.verdict {
        Verdict::Fits => (FitBadge::FitsGpu, "This model fits entirely in your graphics card's memory, so it runs at full speed."),
        Verdict::Ram => (FitBadge::RamHelp, "This model runs well, using some of your computer's RAM as well as your graphics card."),
        Verdict::No => (FitBadge::WontRun, "This model is too big for your PC with these settings."),
    };
    let mut why = if plan.why.is_empty() {
        base.to_string()
    } else {
        format!("{base} {}", plan.why)
    };
    if let Some(note) = others_note(plan) {
        why = format!("{why} {note}");
    }
    Fit {
        badge,
        estimate: false,
        why,
        largest_context: plan.largest_context.clone(),
        split: plan.split.clone(),
        from_ssd: badge == FitBadge::RamHelp && plan.mmap_experts,
    }
}

/// When a model won't start and other programs hold a good part of the graphics card, says so in plain words: that
/// memory is often the difference (a desktop with several screens, a browser and Discord can hold 3 GB or more).
pub fn others_note(plan: &Plan) -> Option<String> {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    if plan.verdict != Verdict::No || plan.others_on_card < 1 << 30 {
        return None;
    }
    Some(format!(
        "Other programs, or a model that is already running, are using {:.1} GB of graphics memory right now (the \
         desktop, browsers, Discord, games and overlays count too). Closing some of them, or turning off their \
         hardware acceleration, can make room.",
        plan.others_on_card as f64 / GIB
    ))
}

/// Guesses the fit from the model's size before it is downloaded, assuming it may be read from an SSD.
pub fn estimate_fit(total_size: u64, vram_bytes: u64, ram_available_bytes: u64) -> Fit {
    estimate_fit_with(total_size, vram_bytes, ram_available_bytes, true)
}

/// Like [`estimate_fit`], with `mmap_ok` saying whether the models drive is an SSD (so the model can be read from disk).
pub fn estimate_fit_with(
    total_size: u64,
    vram_bytes: u64,
    ram_available_bytes: u64,
    mmap_ok: bool,
) -> Fit {
    let size = total_size as f64;
    let vram = vram_bytes as f64;
    let ram = ram_available_bytes as f64;
    let in_ram = size <= vram + 0.8 * ram;
    let (badge, why) = if size <= 0.85 * vram {
        (
            FitBadge::FitsGpu,
            "Should fit entirely in your graphics card's memory (estimated from the file size).",
        )
    } else if in_ram {
        (
            FitBadge::RamHelp,
            "Should run, using some of your computer's RAM as well (estimated from the file size).",
        )
    } else if mmap_ok && total_size <= vram_bytes + ram_available_bytes + 64 * GIB {
        (
            FitBadge::RamHelp,
            "Should run, reading part of the model from your SSD as it goes (estimated from the file size).",
        )
    } else {
        (
            FitBadge::WontRun,
            "This is probably too big for your PC (estimated from the file size).",
        )
    };
    Fit {
        badge,
        estimate: true,
        why: why.into(),
        largest_context: BTreeMap::new(),
        split: None,
        from_ssd: badge == FitBadge::RamHelp && !in_ram,
    }
}

/// Stops a helper program from flashing a console window on Windows.
pub(crate) fn no_window(cmd: &mut tokio::process::Command) {
    crate::proc::quiet(cmd);
}

/// Runs `basalt --model <path> --serve --kv <kv> --max-context <ctx> --gpu <gpu> --gpu-plan` and parses its answer.
pub async fn run_plan(
    basalt_dir: &Path,
    model_path: &Path,
    kv: &str,
    ctx: u64,
    gpu: &str,
    mmap_experts: bool,
    env: &[(String, String)],
) -> Result<Plan> {
    run_plan_with(basalt_dir, model_path, kv, ctx, gpu, mmap_experts, &[], env).await
}

/// [`run_plan`] with more of Basalt's own options after `--gpu-plan` (for example `--gpu-mode peer` or
/// `--max-running 4`), so the plan answers for the choice that would really start.
#[allow(clippy::too_many_arguments)]
pub async fn run_plan_with(
    basalt_dir: &Path,
    model_path: &Path,
    kv: &str,
    ctx: u64,
    gpu: &str,
    mmap_experts: bool,
    extra: &[String],
    env: &[(String, String)],
) -> Result<Plan> {
    match run_plan_once(basalt_dir, model_path, kv, ctx, gpu, mmap_experts, extra, env).await {
        // Each model family takes its own memory formats (Gemma 4: fp16 or fp8; Qwen: int8, nvfp4…). When Basalt
        // refuses the one Onyx asked for, ask once more with the closest one it named.
        Err(KvRefused(Some(other), _)) => {
            run_plan_once(basalt_dir, model_path, &other, ctx, gpu, mmap_experts, extra, env)
                .await
                .map_err(|e| e.1)
        }
        r => r.map_err(|e| e.1),
    }
}

/// A failed plan, with the accepted memory format to try instead when Basalt refused the one asked for.
struct KvRefused(Option<String>, OnyxError);

#[allow(clippy::too_many_arguments)]
async fn run_plan_once(
    basalt_dir: &Path,
    model_path: &Path,
    kv: &str,
    ctx: u64,
    gpu: &str,
    mmap_experts: bool,
    extra: &[String],
    env: &[(String, String)],
) -> std::result::Result<Plan, KvRefused> {
    let fail = |e: OnyxError| KvRefused(None, e);
    let exe = basalt_dir.join("bin").join(basalt_exe());
    if !exe.is_file() {
        return Err(fail(OnyxError::Tool("Basalt is not installed yet".into())));
    }
    let mut cmd = crate::proc::command(&exe);
    cmd.current_dir(basalt_dir)
        .arg("--model")
        .arg(model_path)
        .args([
            "--serve",
            "--kv",
            kv,
            "--max-context",
            &ctx.to_string(),
            "--gpu",
            gpu,
            "--gpu-plan",
        ])
        .args(if mmap_experts {
            &["--mmap-experts"][..]
        } else {
            &[][..]
        })
        .args(extra)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    for (k, v) in env {
        cmd.env(k, v);
    }
    no_window(&mut cmd);
    let out = tokio::time::timeout(Duration::from_secs(90), crate::proc::output(&mut cmd))
        .await
        .map_err(|_| fail(OnyxError::Tool("Basalt took too long to check this model.".into())))?
        .map_err(|e| fail(OnyxError::Tool(format!("Basalt could not start ({e})"))))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let Some(start) = stdout.find('{') else {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(KvRefused(
            kv_substitute(&err, kv),
            OnyxError::Tool(format!(
                "Basalt's memory check printed nothing. {}",
                err.lines().last().unwrap_or("")
            )),
        ));
    };
    let mut plan = parse_plan(&stdout[start..]).map_err(fail)?;
    plan.mmap_experts = mmap_experts;
    if mmap_experts {
        plan.split = plan.split.take().map(MemorySplit::read_from_ssd);
    }
    Ok(plan)
}

/// When Basalt refuses `--kv <wanted>` for this model ("--kv int8: invalid value; accepted: fp16 (default), fp8"),
/// the accepted format closest to what was wanted: the memory-saving ones first, then the model's default.
/// None when the message is something else, or names nothing new to try.
pub fn kv_substitute(stderr: &str, wanted: &str) -> Option<String> {
    let line = stderr
        .lines()
        .find(|l| l.contains("--kv") && l.contains("invalid value") && l.contains("accepted:"))?;
    let list = line.split("accepted:").nth(1)?;
    let mut default = None;
    let accepted: Vec<String> = list
        .split(',')
        .filter_map(|part| {
            let name = part.split_whitespace().next()?.trim().to_string();
            if part.contains("(default)") {
                default = Some(name.clone());
            }
            (!name.is_empty()).then_some(name)
        })
        .collect();
    let prefer: &[&str] = if wanted == "nvfp4" {
        &["nvfp4", "fp8", "int8"]
    } else {
        &["int8", "fp8"]
    };
    prefer
        .iter()
        .map(|p| p.to_string())
        .find(|p| accepted.contains(p))
        .or(default)
        .or_else(|| accepted.first().cloned())
        .filter(|k| k != wanted)
}

/// Plans like Onyx Studio will start the model: if the model only fails because its experts don't fit in
/// RAM, plans again reading them from the drive (`--mmap-experts`), which is what the config then uses.
/// `user_choice` is the Advanced "Where model parts live" setting, when the user set one.
#[allow(clippy::too_many_arguments)]
pub async fn run_plan_auto(
    basalt_dir: &Path,
    model_path: &Path,
    kv: &str,
    ctx: u64,
    gpu: &str,
    user_choice: Option<bool>,
    env: &[(String, String)],
) -> Result<Plan> {
    run_plan_auto_with(basalt_dir, model_path, kv, ctx, gpu, user_choice, &[], env).await
}

/// [`run_plan_auto`] with more of Basalt's own options (see [`run_plan_with`]).
#[allow(clippy::too_many_arguments)]
pub async fn run_plan_auto_with(
    basalt_dir: &Path,
    model_path: &Path,
    kv: &str,
    ctx: u64,
    gpu: &str,
    user_choice: Option<bool>,
    extra: &[String],
    env: &[(String, String)],
) -> Result<Plan> {
    if user_choice == Some(true) {
        return run_plan_with(basalt_dir, model_path, kv, ctx, gpu, true, extra, env).await;
    }
    let first = run_plan_with(basalt_dir, model_path, kv, ctx, gpu, false, extra, env).await?;
    if !needs_mmap_retry(&first, user_choice) {
        return Ok(first);
    }
    match run_plan_with(basalt_dir, model_path, kv, ctx, gpu, true, extra, env).await {
        Ok(second) if second.verdict != Verdict::No => Ok(second),
        _ => Ok(first),
    }
}

/// The shortest conversation length worth offering (in tokens).
pub const MIN_USEFUL_CONTEXT: u64 = 4096;

/// When a plan says "won't run" only because the conversation length asked for is too long, the shorter length
/// that does start (a power of two, Basalt's own largest start for this memory format), else None.
pub fn shorter_context_that_starts(plan: &Plan, asked: u64) -> Option<u64> {
    if plan.verdict != Verdict::No {
        return None;
    }
    let starts = plan.largest_context.get(&plan.kv)?.starts;
    if starts == 0 || starts >= asked {
        return None;
    }
    // A power of two, as the config's own length is (autoconfig::resolve_context): 98k that start becomes 64k.
    let c = 1u64 << (63 - starts.leading_zeros());
    (c >= MIN_USEFUL_CONTEXT).then_some(c)
}

/// [`run_plan_auto`], and when the model only fails because the conversation length is too long for the memory left
/// (a 12B model on a 16 GB card, say), the plan for the longest length that starts, which is what Onyx then uses.
pub async fn run_plan_fitting(
    basalt_dir: &Path,
    model_path: &Path,
    kv: &str,
    ctx: u64,
    gpu: &str,
    user_choice: Option<bool>,
    env: &[(String, String)],
) -> Result<Plan> {
    run_plan_fitting_with(basalt_dir, model_path, kv, ctx, gpu, user_choice, &[], env).await
}

/// [`run_plan_fitting`] with more of Basalt's own options (see [`run_plan_with`]), for example
/// `--plan-reclaim-mib` so the plan judges the hardware rather than what is free this minute.
#[allow(clippy::too_many_arguments)]
pub async fn run_plan_fitting_with(
    basalt_dir: &Path,
    model_path: &Path,
    kv: &str,
    ctx: u64,
    gpu: &str,
    user_choice: Option<bool>,
    extra: &[String],
    env: &[(String, String)],
) -> Result<Plan> {
    let first =
        run_plan_auto_with(basalt_dir, model_path, kv, ctx, gpu, user_choice, extra, env).await?;
    let Some(shorter) = shorter_context_that_starts(&first, ctx) else {
        return Ok(first);
    };
    match run_plan_auto_with(basalt_dir, model_path, &first.kv, shorter, gpu, user_choice, extra, env)
        .await
    {
        Ok(second) if second.verdict != Verdict::No => Ok(second),
        _ => Ok(first),
    }
}

/// Whether a plan that says "won't run" is worth trying again with experts read from the drive.
pub fn needs_mmap_retry(plan: &Plan, user_choice: Option<bool>) -> bool {
    plan.verdict == Verdict::No && user_choice != Some(false)
}

// ---------- P38: using several graphics cards, and several requests at once ----------

/// Where plans come from, so the previews below can be tested without Basalt.
#[async_trait::async_trait]
pub trait PlanSource: Send + Sync {
    /// Basalt's memory plan for graphics cards `gpu` (its `--gpu` value) plus `extra` options after `--gpu-plan`.
    async fn plan(&self, gpu: &str, extra: &[String]) -> Result<Plan>;
}

/// Plans from the installed Basalt, the way Onyx Studio would start the model.
pub struct BasaltPlans<'a> {
    pub basalt_dir: &'a Path,
    pub model_path: &'a Path,
    pub kv: &'a str,
    pub ctx: u64,
    /// The Advanced "Where model parts live" choice, when the person made one.
    pub user_mmap: Option<bool>,
    pub env: &'a [(String, String)],
}

#[async_trait::async_trait]
impl PlanSource for BasaltPlans<'_> {
    async fn plan(&self, gpu: &str, extra: &[String]) -> Result<Plan> {
        run_plan_auto_with(
            self.basalt_dir,
            self.model_path,
            self.kv,
            self.ctx,
            gpu,
            self.user_mmap,
            extra,
            self.env,
        )
        .await
    }
}

/// Basalt's three ways for cards to work together (`gpu-mode`), in the order Onyx Studio recommends them when the
/// memory check ties. docs/configuration/gpus.md: peer "where one card is much larger or faster", split "for a model
/// or context that does not fit one card" (it costs a fixed part of every step to cross between cards), and the
/// server's pool answers several requests at once, each one on a single card.
pub const GPU_MODES: [&str; 3] = ["peer", "split", "pool"];

/// The name and plain-words meaning of a mode, from what Basalt's documents say about it.
pub fn mode_words(mode: &str) -> (&'static str, &'static str) {
    match mode {
        "peer" => (
            "Share the work",
            "Your main card runs the model; the other cards hold and work on the parts that don't fit on it (and help read long prompts), so less of the model waits in RAM. Usually the fastest for one person.",
        ),
        "split" => (
            "Split the model in layers",
            "The model's layers are divided between the cards, so each card holds a part. Best when the model doesn't fit on one card; every step passes from one card to the next, which costs a little speed.",
        ),
        _ => (
            "A copy on each card",
            "Each card runs its own whole copy of the model. One answer is no faster, but several requests are answered at the same time. Every card needs room for the whole model.",
        ),
    }
}

/// One way of using all the cards, checked by Basalt's memory planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuModePreview {
    /// Basalt's word: `peer`, `split` or `pool`.
    pub mode: String,
    pub title: String,
    pub plain: String,
    /// The planner says the model can start this way.
    pub available: bool,
    /// The planner's verdict for this way (None when it could not plan it).
    pub fit: Option<Fit>,
    /// Why it can't be used, in Basalt's words (empty when available).
    pub unavailable_why: String,
    /// The way Onyx Studio picks for you.
    pub recommended: bool,
}

fn verdict_rank(v: Verdict) -> u8 {
    match v {
        Verdict::Fits => 2,
        Verdict::Ram => 1,
        Verdict::No => 0,
    }
}

/// "Across your 2 graphics cards (48.0 GB) the model uses …", the multi-card version of the memory sentence.
fn describe_cards(split: &MemorySplit, cards: usize) -> String {
    let gb = |b: u64| format!("{:.1} GB", b as f64 / 1e9);
    let card_total = split.gpu_model + split.conversation + split.free;
    let mut t = format!(
        "Across your {cards} graphics cards ({} together) the model uses {} and the conversation memory {}, leaving {} free.",
        gb(card_total),
        gb(split.gpu_model),
        gb(split.conversation),
        gb(split.free)
    );
    if split.ram_model > 0 {
        t.push_str(&format!(
            " Another {} of the model {}.",
            gb(split.ram_model),
            if split.from_ssd {
                "is read from your SSD"
            } else {
                "sits in RAM"
            }
        ));
    } else {
        t.push_str(" The whole model fits on the cards.");
    }
    t
}

/// Asks the planner about each mode and picks the recommended one. Peer and split are planned as Basalt's engine
/// starts them (`--gpu <cards> --gpu-mode <mode> --gpu-plan`). Pool is the server's mode: the engine's planner does
/// not take it, and each replica is a single-card engine that needs room for the whole model, so it is planned card
/// by card (`--gpu <card> --gpu-plan`) and fits only as well as its tightest card.
///
/// The recommendation is peer or split, whichever the planner rates better (ties go to peer, Basalt's advice for
/// one person); pool is recommended only when neither of them can run, since it makes no single answer faster.
pub async fn preview_gpu_modes(
    src: &dyn PlanSource,
    gpu: &str,
    cards: usize,
) -> Vec<GpuModePreview> {
    let mut out = Vec::new();
    let mut best: Option<(usize, u8)> = None;
    for (i, mode) in GPU_MODES.iter().enumerate() {
        let (title, plain) = mode_words(mode);
        let planned = if *mode == "pool" {
            plan_pool(src, gpu).await
        } else {
            src.plan(gpu, &["--gpu-mode".to_string(), mode.to_string()])
                .await
        };
        let (available, fit, why) = match planned {
            Ok(plan) if plan.verdict != Verdict::No => {
                let mut fit = fit_from_plan(&plan);
                if *mode != "pool" {
                    if let Some(split) = fit.split.as_mut() {
                        split.sentence = describe_cards(split, cards);
                    }
                }
                let counts = *mode != "pool" || best.is_none();
                if counts && best.is_none_or(|(_, r)| verdict_rank(plan.verdict) > r) {
                    best = Some((i, verdict_rank(plan.verdict)));
                }
                (true, Some(fit), String::new())
            }
            Ok(plan) => {
                let fit = fit_from_plan(&plan);
                let why = if plan.why.is_empty() {
                    "The memory check says the model is too big this way.".to_string()
                } else {
                    plan.why.clone()
                };
                (false, Some(fit), why)
            }
            Err(e) => (false, None, e.message()),
        };
        out.push(GpuModePreview {
            mode: mode.to_string(),
            title: title.into(),
            plain: plain.into(),
            available,
            fit,
            unavailable_why: why,
            recommended: false,
        });
    }
    if let Some((i, _)) = best {
        out[i].recommended = true;
    }
    out
}

/// A pool planned replica by replica: each card alone. The answer is the tightest card's plan.
async fn plan_pool(src: &dyn PlanSource, gpu: &str) -> Result<Plan> {
    let cards: Vec<&str> = gpu.split(',').map(str::trim).filter(|c| !c.is_empty()).collect();
    if cards.len() < 2 || cards.contains(&"all") {
        return Err(OnyxError::Invalid(
            "A copy on each card needs two or more cards.".into(),
        ));
    }
    let mut worst: Option<Plan> = None;
    for card in cards {
        let plan = src.plan(card, &[]).await?;
        let tighter = worst.as_ref().is_none_or(|w| {
            verdict_rank(plan.verdict) < verdict_rank(w.verdict)
                || (verdict_rank(plan.verdict) == verdict_rank(w.verdict)
                    && plan.split.as_ref().map(|s| s.free) < w.split.as_ref().map(|s| s.free))
        });
        if tighter {
            worst = Some(plan);
        }
    }
    worst.ok_or_else(|| OnyxError::Invalid("No cards to check.".into()))
}

/// What answering several requests at once costs, by the memory planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConcurrencyPreview {
    pub requests: u32,
    /// Graphics memory that is no longer free compared with one request at a time (bytes).
    pub extra_bytes: u64,
    pub badge: FitBadge,
    /// Plain-words sentence for the screen.
    pub sentence: String,
}

/// Plans `base` (the choice of cards, without `--max-running`) and the same with `--max-running <requests>`,
/// and says what the difference is. Basalt sizes its batch buffers for this number at start, so more costs memory.
pub async fn preview_max_running(
    src: &dyn PlanSource,
    gpu: &str,
    base: &[String],
    requests: u32,
) -> Result<ConcurrencyPreview> {
    let requests = requests.clamp(1, 8);
    let one = src.plan(gpu, base).await?;
    if requests == 1 {
        return Ok(ConcurrencyPreview {
            requests,
            extra_bytes: 0,
            badge: fit_from_plan(&one).badge,
            sentence: "One request at a time. Nothing extra is reserved.".into(),
        });
    }
    let mut args = base.to_vec();
    args.extend(["--max-running".to_string(), requests.to_string()]);
    let many = src.plan(gpu, &args).await?;
    let free = |p: &Plan| p.split.as_ref().map(|s| s.free).unwrap_or(0);
    let extra = free(&one).saturating_sub(free(&many));
    let fit = fit_from_plan(&many);
    let gb = |b: u64| format!("{:.1} GB", b as f64 / 1e9);
    let sentence = match (fit.badge, extra) {
        (FitBadge::WontRun, _) => format!(
            "Answering {requests} requests at once doesn't fit on your PC with these settings. Pick a smaller number."
        ),
        (_, 0) => format!(
            "Answering {requests} requests at once: Basalt's memory check shows no extra graphics memory to reserve."
        ),
        (_, e) => format!(
            "Answering {requests} requests at once reserves about {} more graphics memory, which leaves {} free.",
            gb(e),
            gb(free(&many))
        ),
    };
    Ok(ConcurrencyPreview {
        requests,
        extra_bytes: extra,
        badge: fit.badge,
        sentence,
    })
}

/// How many requests to suggest answering at once: 1 for one person; more when paired devices or a coding app
/// also use this PC (you, each device, and the app each count as one user), never above 4.
pub fn suggest_max_running(paired_devices: usize, coding_app_connected: bool) -> u32 {
    let users = 1 + paired_devices + usize::from(coding_app_connected);
    (users.min(4)) as u32
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_too_long_conversation_falls_back_to_the_longest_that_starts() {
        use super::{parse_plan, shorter_context_that_starts, Verdict};
        let mut p = parse_plan(FIXTURE).unwrap();
        let kv = p.kv.clone();
        p.verdict = Verdict::No;
        p.largest_context.get_mut(&kv).unwrap().starts = 20_000;
        assert_eq!(shorter_context_that_starts(&p, 131_072), Some(16_384));
        // Too short to be useful, or not shorter than asked, or the plan fits: no fallback.
        p.largest_context.get_mut(&kv).unwrap().starts = 3_000;
        assert_eq!(shorter_context_that_starts(&p, 131_072), None);
        p.largest_context.get_mut(&kv).unwrap().starts = 200_000;
        assert_eq!(shorter_context_that_starts(&p, 131_072), None);
        // Weights that don't fit: nothing starts, so no fallback.
        p.largest_context.get_mut(&kv).unwrap().starts = 0;
        assert_eq!(shorter_context_that_starts(&p, 131_072), None);
        p.largest_context.get_mut(&kv).unwrap().starts = 20_000;
        p.verdict = Verdict::Fits;
        assert_eq!(shorter_context_that_starts(&p, 131_072), None);
    }

    #[test]
    fn a_refusal_says_how_much_other_programs_hold() {
        use super::{fit_from_plan, parse_plan, Verdict};
        let mut p = parse_plan(FIXTURE).unwrap();
        // The fixture's card: 17,066,360,832 total, 13,824,024,576 free before the model.
        assert_eq!(p.others_on_card, 17_066_360_832 - 13_824_024_576);
        assert!(!fit_from_plan(&p).why.contains("Other programs"));
        p.verdict = Verdict::No;
        assert!(fit_from_plan(&p).why.contains("are using 3.0 GB of graphics memory"));
        p.others_on_card = 200 << 20;
        assert!(!fit_from_plan(&p).why.contains("Other programs"));
    }

    #[test]
    fn kv_refusals_pick_the_closest_accepted_format() {
        use super::kv_substitute;
        let gemma = "basalt gemma4: error: --kv int8: invalid value; accepted: fp16 (default), fp8";
        assert_eq!(kv_substitute(gemma, "int8").as_deref(), Some("fp8"));
        assert_eq!(kv_substitute(gemma, "nvfp4").as_deref(), Some("fp8"));
        let deepseek = "error: --kv nvfp4: invalid value; accepted: fp8 (default), fp16";
        assert_eq!(kv_substitute(deepseek, "nvfp4").as_deref(), Some("fp8"));
        let hy = "error: --kv int8: invalid value; accepted: fp16 (default), fp8, f32";
        assert_eq!(kv_substitute(hy, "int8").as_deref(), Some("fp8"));
        let only = "error: --kv int8: invalid value; accepted: fp16 (default)";
        assert_eq!(kv_substitute(only, "int8").as_deref(), Some("fp16"));
        // Another error, or nothing new to try, is not retried.
        assert_eq!(kv_substitute("error: model file not found", "int8"), None);
        assert_eq!(kv_substitute("error: --kv fp8: invalid value; accepted: fp8 (default)", "fp8"), None);
    }

    use super::*;

    const FIXTURE: &str = include_str!("../../../docs/reference/fixtures/basalt-plan.json");

    #[test]
    fn parses_the_reference_plan() {
        let p = parse_plan(FIXTURE).unwrap();
        assert_eq!(p.verdict, Verdict::Ram);
        assert_eq!(p.kv, "int8");
        assert_eq!(p.context, 131_072);
        assert_eq!(p.largest_context["int8"].starts, 691_200);
        assert_eq!(p.largest_context["nvfp4"].starts, 1_048_576);
        assert_eq!(p.host_total, 19_123_614_060);
        assert_eq!(p.host_available, 13_995_663_360);
    }

    #[test]
    fn memory_split_adds_up_and_reads_plainly() {
        let p = parse_plan(FIXTURE).unwrap();
        let split = p.split.clone().expect("the fixture lists a card");
        // Card: 17,066,360,832 total. Model on card = weights + experts + workspace + runtime.
        assert_eq!(
            split.gpu_model,
            2_707_323_904 + 9_552_991_744 + 179_921_120 + 526_082_492
        );
        assert_eq!(split.conversation, 123_153_408);
        assert_eq!(
            split.free,
            17_066_360_832 - split.gpu_model - split.conversation
        );
        // The rest of the experts (18,119,557,120 in all) are in RAM.
        assert_eq!(split.ram_model, 18_119_557_120 - 9_552_991_744);
        // The graphics-card parts add up to the card, and all four to the card plus RAM.
        assert_eq!(
            split.gpu_model + split.conversation + split.free,
            17_066_360_832
        );
        assert_eq!(split.total(), 17_066_360_832 + split.ram_model);
        assert_eq!(
            split.sentence,
            "On your 17.1 GB graphics card the model uses 13.0 GB and the conversation memory 0.1 GB, leaving 4.0 GB free. Another 8.6 GB of the model sits in RAM."
        );
        assert_eq!(fit_from_plan(&p).split, p.split);
    }

    #[test]
    fn memory_split_wording_without_ram_and_never_over_the_card() {
        let s = MemorySplit::new(10_000_000_000, 0, 1_000_000_000, 5_000_000_000);
        assert!(s.sentence.contains("The whole model fits on the card."));
        assert!(!s.sentence.contains("RAM"));
        assert_eq!(s.total(), 16_000_000_000);
        // Parts that are larger than the card are squeezed to fit it, so the bar never overflows.
        let cards = vec![RawCard {
            total: 1_000,
            free: 0,
            weights: 5_000,
            kv: RawCardKv { bytes: 200 },
            workspace: 0,
            runtime: 0,
            vision: 0,
            experts: RawExperts { bytes: 0 },
        }];
        let s = split_from_cards(&cards, 0).unwrap();
        assert_eq!(s.gpu_model + s.conversation + s.free, 1_000);
        assert_eq!(s.free, 0);
        assert!(split_from_cards(&[], 5).is_none());
    }

    #[test]
    fn plan_verdicts_map_to_badges() {
        let mut p = parse_plan(FIXTURE).unwrap();
        let fit = fit_from_plan(&p);
        assert_eq!(fit.badge, FitBadge::RamHelp);
        assert!(!fit.estimate);
        assert_eq!(fit.largest_context.len(), 5);
        p.verdict = Verdict::Fits;
        assert_eq!(fit_from_plan(&p).badge, FitBadge::FitsGpu);
        p.verdict = Verdict::No;
        p.why = "Needs 40 GiB more RAM.".into();
        let f = fit_from_plan(&p);
        assert_eq!(f.badge, FitBadge::WontRun);
        assert!(f.why.contains("40 GiB"));
    }

    #[test]
    fn a_plan_with_an_error_is_an_error() {
        let e = parse_plan(r#"{"error":"model file not found","memory":null}"#).unwrap_err();
        assert!(e.message().contains("model file not found"));
        assert!(parse_plan("not json").is_err());
    }

    #[test]
    fn estimates_for_models_not_downloaded_yet() {
        let vram = 16_303 * MIB;
        let ram = 13 * GIB;
        // Qwen4 NVFP4, 34.4 GB, on the reference machine.
        let f = estimate_fit(34_384_266_513, vram, ram);
        assert_eq!(f.badge, FitBadge::RamHelp);
        assert!(f.estimate);
        // 0.9.1: more than the card and RAM hold, so part of it is read from the SSD as it runs.
        assert!(f.from_ssd);
        assert!(!estimate_fit(34_384_266_513, vram, 27 * GIB).from_ssd);
        // Gemma 4 12B, 14.4 GB.
        assert_eq!(
            estimate_fit(14_400_000_000, vram, ram).badge,
            FitBadge::FitsGpu
        );
        // Far too big even with the disk.
        assert_eq!(estimate_fit(200 * GIB, vram, ram).badge, FitBadge::WontRun);
        // Without an SSD to read from, RAM must hold the rest.
        assert_eq!(
            estimate_fit_with(34_384_266_513, vram, ram, false).badge,
            FitBadge::WontRun
        );
        assert_eq!(
            estimate_fit_with(20 * GIB, vram, ram, false).badge,
            FitBadge::RamHelp
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_plan_runs_basalt_with_the_plan_flags() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        let exe = dir.path().join("bin").join(basalt_exe());
        let script = format!(
            "#!/bin/sh\necho \"args: $@\" >&2\ncat <<'EOF'\nsome log line\n{}\nEOF\n",
            FIXTURE
        );
        std::fs::write(&exe, script).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let p = run_plan(
            dir.path(),
            Path::new("/m/q.basalt"),
            "int8",
            131_072,
            "0",
            false,
            &[],
        )
        .await
        .unwrap();
        assert_eq!(p.verdict, Verdict::Ram);
        assert!(!p.mmap_experts);
    }

    #[test]
    fn only_a_wont_run_plan_is_retried_and_never_against_the_users_choice() {
        let mut p = parse_plan(FIXTURE).unwrap();
        assert!(!needs_mmap_retry(&p, None));
        p.verdict = Verdict::No;
        assert!(needs_mmap_retry(&p, None));
        assert!(!needs_mmap_retry(&p, Some(false)));
    }

    /// A fake Basalt that says "won't run" unless `--mmap-experts` is passed, as the real one does when the
    /// experts need more RAM than is free (Shy's first install, 2026-12-17).
    #[cfg(unix)]
    fn fake_basalt(dir: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let exe = dir.join("bin").join(basalt_exe());
        let no = FIXTURE
            .replacen("\"verdict\": \"ram\"", "\"verdict\": \"no\"", 1)
            .replacen(
                "\"why\": \"\"",
                "\"why\": \"the experts need 16 GiB of RAM, 10 GiB is available\"",
                1,
            );
        assert_ne!(no, FIXTURE);
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in *--mmap-experts*) cat <<'EOF'\n{FIXTURE}\nEOF\n;; *) cat <<'EOF'\n{no}\nEOF\n;; esac\n"
        );
        std::fs::write(&exe, script).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn short_ram_plans_again_reading_experts_from_the_drive() {
        let dir = tempfile::tempdir().unwrap();
        fake_basalt(dir.path());
        let m = Path::new("/m/q.basalt");
        let p = run_plan_auto(dir.path(), m, "int8", 131_072, "0", None, &[])
            .await
            .unwrap();
        assert_eq!(p.verdict, Verdict::Ram);
        assert!(p.mmap_experts);
        assert_eq!(fit_from_plan(&p).badge, FitBadge::RamHelp);
        let sentence = p.split.as_ref().map(|s| s.sentence.clone());
        if let Some(sentence) = sentence {
            assert!(sentence.contains("read from your SSD"), "{sentence}");
            assert!(!sentence.contains("sits in RAM"));
        }
        // The user chose "Keep in RAM": respect it and report the real answer.
        let p = run_plan_auto(dir.path(), m, "int8", 131_072, "0", Some(false), &[])
            .await
            .unwrap();
        assert_eq!(p.verdict, Verdict::No);
        assert!(!p.mmap_experts);
        // The user chose "Read from SSD": one plan, with the flag.
        let p = run_plan_auto(dir.path(), m, "int8", 131_072, "0", Some(true), &[])
            .await
            .unwrap();
        assert!(p.mmap_experts);
    }
}

#[cfg(test)]
mod multi_gpu_tests {
    use super::*;
    use std::sync::Mutex;
    use serde_json::Value;

    const PEER: &str = include_str!("../tests/fixtures/basalt-plan-two-cards-peer.json");
    const PEER_X4: &str = include_str!("../tests/fixtures/basalt-plan-two-cards-peer-x4.json");
    const SPLIT: &str = include_str!("../tests/fixtures/basalt-plan-two-cards-split.json");
    const POOL: &str = include_str!("../tests/fixtures/basalt-plan-two-cards-pool.json");

    /// Answers like Basalt's `--gpu-plan` would for each option, from fixtures.
    struct Fixtures {
        asked: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl PlanSource for Fixtures {
        async fn plan(&self, gpu: &str, extra: &[String]) -> Result<Plan> {
            self.asked.lock().unwrap().push(format!("--gpu {gpu} {}", extra.join(" ")));
            let text = if extra.iter().any(|a| a == "--max-running") {
                PEER_X4
            } else if extra.iter().any(|a| a == "split") {
                SPLIT
            } else if !gpu.contains(',') {
                // One card alone: what each replica of a pool is planned as.
                POOL
            } else {
                PEER
            };
            parse_plan(text)
        }
    }

    #[tokio::test]
    async fn previews_each_mode_and_recommends_the_best_fit() {
        let src = Fixtures { asked: Mutex::new(vec![]) };
        let p = preview_gpu_modes(&src, "0,1", 2).await;
        assert_eq!(p.iter().map(|m| m.mode.as_str()).collect::<Vec<_>>(), ["peer", "split", "pool"]);
        assert_eq!(p.iter().map(|m| m.available).collect::<Vec<_>>(), [true, true, false]);
        assert_eq!(p.iter().map(|m| m.recommended).collect::<Vec<_>>(), [true, false, false]);
        assert!(p[0].fit.as_ref().unwrap().split.as_ref().unwrap().sentence.starts_with("Across your 2 graphics cards"));
        assert!(p[2].unavailable_why.contains("too big"));
        let asked = src.asked.lock().unwrap();
        assert_eq!(asked[0], "--gpu 0,1 --gpu-mode peer");
        // Basalt's engine planner takes only peer, split and tensor: a pool is planned card by card.
        assert!(!asked.iter().any(|a| a.contains("pool")), "{asked:?}");
        assert_eq!(asked[2], "--gpu 0 ");
    }

    /// Answers every plan with one verdict, or refuses the modes listed.
    struct Verdicts {
        multi: &'static str,
        single: &'static str,
        refuse: Vec<&'static str>,
    }

    #[async_trait::async_trait]
    impl PlanSource for Verdicts {
        async fn plan(&self, gpu: &str, extra: &[String]) -> Result<Plan> {
            if self.refuse.iter().any(|m| extra.iter().any(|a| a == m)) {
                return Err(OnyxError::Tool("gpu-mode: the model does not run it".into()));
            }
            let mut text: Value = serde_json::from_str(PEER).unwrap();
            let v = if gpu.contains(',') { self.multi } else { self.single };
            text["memory"]["verdict"] = Value::String(v.into());
            parse_plan(&text.to_string())
        }
    }

    #[tokio::test]
    async fn a_pool_is_never_recommended_over_peer_or_split_for_one_person() {
        // The pool fits better (each card holds every expert) but makes no single answer faster.
        let src = Verdicts { multi: "ram", single: "fits", refuse: vec![] };
        let p = preview_gpu_modes(&src, "0,1", 2).await;
        assert!(p[2].available);
        assert_eq!(p.iter().map(|m| m.recommended).collect::<Vec<_>>(), [true, false, false]);
        // Only when neither peer nor split can run is the pool the one to pick.
        let src = Verdicts { multi: "ram", single: "fits", refuse: vec!["peer", "split"] };
        let p = preview_gpu_modes(&src, "0,1", 2).await;
        assert_eq!(p.iter().map(|m| m.recommended).collect::<Vec<_>>(), [false, false, true]);
        assert!(p[0].unavailable_why.contains("does not run it"));
    }

    #[test]
    fn the_layer_split_words_match_basalts_docs() {
        // Qwen4-35B-A3B's DFlash 2 drafter runs with a layer split (docs/models/qwen4-35b-a3b.md); only `dmtp` doesn't.
        let (_, split) = mode_words("split");
        assert!(!split.contains("don't run"), "{split}");
        assert!(split.contains("doesn't fit on one card"));
        assert!(mode_words("pool").1.contains("no faster"));
    }

    #[tokio::test]
    async fn max_running_shows_the_memory_cost() {
        let src = Fixtures { asked: Mutex::new(vec![]) };
        let base = vec!["--gpu-mode".to_string(), "peer".to_string()];
        let one = preview_max_running(&src, "0,1", &base, 1).await.unwrap();
        assert_eq!(one.extra_bytes, 0);
        let four = preview_max_running(&src, "0,1", &base, 4).await.unwrap();
        // 2 cards × (900 MB − 100 MB) of conversation memory.
        assert_eq!(four.extra_bytes, 1_600_000_000);
        assert!(four.sentence.contains("1.6 GB"), "{}", four.sentence);
        assert!(src.asked.lock().unwrap().iter().any(|a| a.ends_with("--max-running 4")));
    }

    #[test]
    fn suggests_two_to_four_when_others_use_this_pc() {
        assert_eq!(suggest_max_running(0, false), 1);
        assert_eq!(suggest_max_running(1, false), 2);
        assert_eq!(suggest_max_running(0, true), 2);
        assert_eq!(suggest_max_running(2, true), 4);
        assert_eq!(suggest_max_running(9, true), 4);
    }
}
