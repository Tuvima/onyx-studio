// TypeScript mirror of the core's serde types (camelCase). Keep in step with crates/core.

/** Name, version and platform of this build. */
export interface AppInfo {
  name: string;
  version: string;
  platform: string;
  arch: string;
}

/** Errors from the core, in plain English, with one optional fix. */
export interface ApiError {
  code: string;
  message: string;
  fix: string | null;
}

// ---- P1: hardware ----

export type OsFamily = "windows" | "linux" | "macos" | "android" | "ios";
export type Role = "host" | "limited-host" | "client";
export type CheckStatus = "ok" | "warn" | "fail";
export type DriveKind = "nvme" | "ssd" | "hdd" | "network" | "removable" | "unknown";
export type DriveSpeed = "fastest" | "fast" | "slow" | "unknown";

export interface OsInfo {
  family: OsFamily;
  name: string;
  version: string;
  arch: string;
}

export interface CpuInfo {
  name: string;
  cores: number;
  threads: number;
  avx2: boolean;
}

export interface RamInfo {
  totalBytes: number;
  availableBytes: number;
}

export interface GpuInfo {
  index: number;
  name: string;
  vramMib: number;
  usedMib: number;
  driver: string;
  computeCap: string;
}

export interface DriveInfo {
  mount: string;
  label: string;
  kind: DriveKind;
  totalBytes: number;
  freeBytes: number;
  speed: DriveSpeed;
}

export interface Check {
  id: string;
  status: CheckStatus;
  title: string;
  detail: string;
  fix: string | null;
}

export interface HardwareReport {
  os: OsInfo;
  cpu: CpuInfo;
  ram: RamInfo;
  gpus: GpuInfo[];
  glibc: string | null;
  drives: DriveInfo[];
  role: Role;
  roleReason: string;
  checks: Check[];
}

// ---- P2/P3: install ----

/** Progress event payload (`onyx://progress`). */
export interface Progress {
  job: string;
  stage: string;
  done: number;
  total: number;
  message: string;
}

export interface InstallStatus {
  installed: boolean;
  version: string | null;
  path: string | null;
  doctorOk: boolean;
  /** P29: this is the person's own Basalt, found on this PC. Onyx Studio never changes it. */
  adopted?: boolean;
}

export interface DoctorGpu {
  index: number;
  name: string;
  arch: string | null;
  vramMib: number | null;
}

export interface DoctorCheck {
  id: string;
  status: CheckStatus;
  title: string;
  detail: string;
  fix: string | null;
  fixUrl: string | null;
}

export interface DoctorReport {
  ok: boolean;
  driverVersion: string | null;
  cudaVersion: string | null;
  gpus: DoctorGpu[];
  cublasVersion: string | null;
  pythonVersion: string | null;
  ramTotalMib: number | null;
  ramAvailableMib: number | null;
  diskFreeBytes: number | null;
  checks: DoctorCheck[];
}

// ---- P13: FFmpeg ----

export interface FfmpegStatus {
  available: boolean;
  version: string | null;
  source: "onyx" | "system" | "none";
  fix: string | null;
}

// ---- P5: catalog ----

export type ModelSource = "onyx-pick" | "basalt-official" | "community" | "added-by-me";
export type Ability = "text" | "pictures" | "video" | "long-documents" | "reasoning" | "tools";

export interface PackFile {
  name: string;
  size: number;
  /** Lowercase hex SHA-256; empty when not known yet. */
  sha256: string;
}

export interface Pack {
  /** Name of the first part. */
  file: string;
  parts: PackFile[];
  totalSize: number;
  quant: string;
}

export interface CatalogModel {
  id: string;
  name: string;
  maker: string;
  description: string;
  source: ModelSource;
  repo: string;
  abilities: Ability[];
  maxContext: number;
  kind: "moe" | "dense";
  packs: Pack[];
  recommendedForVramGib: number | null;
  guideUrl: string | null;
  /** P28: Hugging Face's task in its own words, e.g. "Image-Text-to-Text". */
  task?: string | null;
  /** P28: the model this one was made from, e.g. "Qwen/Qwen4-35B-A3B". */
  baseModel?: string | null;
  /** 0.8: Hugging Face downloads of the repository, when known. */
  downloads?: number | null;
  /** 0.8: RFC 3339 time of the repository's last change, when known. */
  updated?: string | null;
  /** 0.8: every upload that holds exactly the same files, the shown one first. Empty when there is only one. */
  uploads?: Upload[];
  /** 0.8.3: community versions only, the model this is a version of (a list id, or the original repository). */
  family?: string | null;
}

/** One Hugging Face repository holding the files of a model. */
export interface Upload {
  repo: string;
  uploader: string;
  downloads: number | null;
  updated: string | null;
}

export interface LinkInspection {
  repo: string;
  packs: Pack[];
  ggufOnly: boolean;
  message: string;
}

export interface Sources {
  onyxPicks: boolean;
  basaltOfficial: boolean;
  community: boolean;
  addedByMe: boolean;
}

// ---- P6: downloads ----

export type DownloadState = "queued" | "downloading" | "verifying" | "paused" | "done" | "failed" | "cancelled";

export interface DownloadItem {
  id: string;
  modelId: string;
  repo: string;
  file: string;
  parts: PackFile[];
  totalSize: number;
  doneBytes: number;
  state: DownloadState;
  /** Moving average, bytes per second. */
  speedBps: number;
  etaSecs: number | null;
  /** Which file of the pack is being fetched, from 1 (0 before the first starts). */
  fileIndex: number;
  /** How many files the pack has. */
  fileCount: number;
  error: string | null;
  destDir: string;
}

export interface LocalModel {
  id: string;
  file: string;
  path: string;
  size: number;
  catalogId: string | null;
  /** P29: a model the person already had ("yours"): deleting it deletes their file. */
  adopted?: boolean;
  /** P29: what to call an added model that is not in the catalog. */
  name?: string | null;
  /** P29: true once the files matched the official pack. */
  official?: boolean | null;
}

// ---- P7: fit and recommendations ----

export type FitBadge = "fits-gpu" | "ram-help" | "wont-run";

export interface ContextLimit {
  starts: number;
  fits: number;
}

/** How the chosen settings share graphics memory and RAM (bytes), plus a plain-words sentence. */
export interface MemorySplit {
  gpuModel: number;
  ramModel: number;
  conversation: number;
  free: number;
  sentence: string;
  /** P28: the part that is not on the card is read from the SSD, not kept in RAM. */
  fromSsd?: boolean;
}

export interface Fit {
  badge: FitBadge;
  /** True when guessed from the file size (the model isn't downloaded yet). */
  estimate: boolean;
  why: string;
  largestContext: Record<string, ContextLimit>;
  /** Memory split for the chosen settings; missing for estimates. */
  split?: MemorySplit | null;
  /** 0.9.1: the part that doesn't fit on the card is read from the SSD ("Graphics card + SSD"). */
  fromSsd?: boolean;
}

export type Goal = "chat" | "code" | "pictures" | "video" | "long-documents";

export interface Recommendation {
  modelId: string;
  pack: Pack;
  fit: Fit;
  reason: string;
}

// ---- P8: server, settings, power ----

export type ServerState = "stopped" | "starting" | "running" | "asleep" | "crashed" | "external";

export interface ServerStatus {
  state: ServerState;
  /** Loading progress, 0 to 100. */
  percent: number | null;
  model: string | null;
  port: number | null;
  lastLines: string[];
  message: string | null;
}

export type ConversationLength = "standard" | "long" | "longest";
export type Thinking = "off" | "quick" | "deep";

export interface SimpleSettings {
  conversationLength: ConversationLength;
  thinking: Thinking;
  saveMemory: boolean;
}

export interface Preset {
  name: string;
  simple: SimpleSettings;
  advanced: Record<string, unknown>;
}

export interface Settings {
  simple: SimpleSettings;
  /** Overrides in Basalt's own names; only keys of Basalt's config schema. */
  advanced: Record<string, unknown>;
  presets: Preset[];
  /** True once the person changed length, thinking or Save memory themselves (stops the cautious low-memory picks). */
  simpleByHand?: boolean;
}

/** Free memory is short right now (Basalt's own guard is 2 GB). Maps to `get_memory_advice`. */
export interface MemoryAdvice {
  freeMib: number;
  /** True when Standard length and Save memory are being used for this reason. */
  applied: boolean;
  message: string;
}

export type IdleMode = "always" | "idle" | "while-open";
export type Day = "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun";

export interface DeviceHours {
  enabled: boolean;
  /** HH:MM, 24-hour. */
  start: string;
  end: string;
  days: Day[];
}

export interface PowerSettings {
  startWithOs: boolean;
  openWindowAtStart: boolean;
  idleMode: IdleMode;
  idleMinutes: number;
  freeGpuForGames: boolean;
  deviceHours: DeviceHours;
  keepAwakeWhileSharing: boolean;
}

// ---- P9: metrics ----

export interface Metrics {
  tokSLast: number | null;
  ttftS: number | null;
  /** 0 to 1. */
  draftsAcceptRate: number | null;
  vramUsedMib: number;
  vramTotalMib: number;
  expertsOnGpu: number;
  expertsTotal: number;
  expertsSpilled: number;
  contextUsed: number;
  contextCapacity: number;
  state: string;
  /** P38: one line per graphics card (empty on older hosts). */
  gpus?: GpuLive[];
  /** P38: requests Basalt was asked to answer at once, and how many it could fit. */
  batchSlotsAsked?: number | null;
  batchSlotsGranted?: number | null;
}

/** P38: one graphics card's live numbers. */
export interface GpuLive {
  index: number;
  name: string;
  vramUsedMib: number;
  vramTotalMib: number;
  /** 0 to 100. */
  utilPercent: number | null;
}

/** One "Test my speed" result. */
export interface SpeedResult {
  /** RFC 3339 date. */
  date: string;
  model: string;
  /** The settings preset in use ("Custom" when none matches). */
  preset: string;
  tokens: number;
  seconds: number;
  tokensPerSecond: number;
  wordsPerSecond: number;
}

// ---- P10: chats and projects ----

/** Where a model runs: `local`, `openai`, `anthropic`, `gemini`, `openrouter` or `compat:<id>`. */
export interface ModelRef {
  provider: string;
  model: string;
}

export type MessageRole = "user" | "assistant" | "system" | "tool";

export type Part =
  | { kind: "text"; text: string }
  | { kind: "image"; file: string; mime: string }
  | { kind: "document"; file: string; name: string; mime: string }
  /** A tool the AI asked to use (P33). `summary` is plain words, `arguments` is JSON text. */
  | { kind: "tool-call"; id: string; name: string; summary: string; arguments: string }
  /** What a tool returned (on a `tool` message). `status` is `done`, `declined` or `failed`. */
  | { kind: "tool-result"; callId: string; name: string; status: string; content: string };

/** A part the screen sends; pictures and documents carry their bytes as base64. */
export type IncomingPart =
  | { kind: "text"; text: string }
  | { kind: "image"; name: string; mime: string; data: string }
  | { kind: "document"; name: string; mime: string; data: string };

export interface MessageStats {
  tokens: number;
  tokS: number;
  ttftS: number;
}

export interface Message {
  id: string;
  role: MessageRole;
  parts: Part[];
  model: ModelRef | null;
  stats: MessageStats | null;
  reasoning: string | null;
  /** How long the model thought, in milliseconds. Missing on chats saved before it was recorded. */
  reasoningMs?: number | null;
  createdAt: string;
  /** The message this one answers or follows (missing on chats saved before branches existed). */
  parentId?: string | null;
  /** Ids of every version at this spot, oldest first (only present when there is more than one). */
  siblings?: string[];
  /** A line shown under the answer (for example that the exact answer format was off while tools were on). */
  note?: string | null;
}

export interface Chat {
  id: string;
  title: string;
  projectId: string | null;
  createdAt: string;
  updatedAt: string;
  model: ModelRef;
  /** The messages on the branch being shown. */
  messages: Message[];
  /** The saved instruction chosen for this chat, if any. */
  instructionId?: string | null;
  /** Why the last reply didn't arrive. Saved with the chat, so it is still there after a reload. */
  replyError?: ReplyError | null;
}

/** A failed reply, in plain words (saved in the chat). */
export interface ReplyError {
  /** The message it was for; shown under it while that is still the last message. */
  afterMessageId: string | null;
  code: string;
  message: string;
  fix: string | null;
  /** `ram-low`: the engine stopped because the PC is almost out of free memory. Otherwise `other`. */
  kind: "ram-low" | "other";
  freeMib: number | null;
  /** The engine's own words, behind "Show details". */
  details?: string | null;
  /** `low-memory`: the programs using the most memory when it happened. */
  programs?: ProgramMemory[] | null;
}

/** One search result across all chats (P31). The match is `before` + `matched` + `after`. */
export interface SearchHit {
  chatId: string;
  chatTitle: string;
  /** The message to open; null when only the chat's title matched. */
  messageId: string | null;
  role: string;
  before: string;
  matched: string;
  after: string;
  date: string;
}

export type ExportFormat = "markdown" | "html";

/** A chat (or instruction) turned into a file. */
export interface ExportedFile {
  fileName: string;
  mime: string;
  content: string;
}

/** A saved instruction (system prompt) (P32). */
export interface Instruction {
  id: string;
  name: string;
  text: string;
  defaultModel?: ModelRef | null;
  thinking?: "off" | "quick" | "deep" | null;
  createdAt?: string;
}

export interface ChatSummary {
  id: string;
  title: string;
  projectId: string | null;
  updatedAt: string;
  model: ModelRef;
}

export interface ProjectFile {
  name: string;
  path: string;
  size: number;
}

export interface Project {
  id: string;
  name: string;
  instructions: string;
  files: ProjectFile[];
  defaultModel: ModelRef | null;
  createdAt: string;
}

export interface ChatOptions {
  reasoningEffort?: string | null;
  temperature?: number | null;
  /** Tools switched on for this chat (they also have to be on in Settings > Tools, on the PC that runs the AI). */
  useTools?: boolean;
}

export type ToolStatus = "asking" | "running" | "done" | "declined" | "failed";
export type ToolDecision = "once" | "always" | "deny";

/** A tool call as shown on a card (P33). */
export interface ToolEvent {
  callId: string;
  name: string;
  /** Plain words, e.g. "Read D:\\Notes\\budget.txt". */
  summary: string;
  /** The arguments as JSON text (behind "Show details"). */
  arguments: string;
  status: ToolStatus;
  result: string | null;
  /** The MCP connection the tool comes from (P34). Missing for the built-in tools. */
  server?: string | null;
}

/** Settings > Tools. Everything is off until turned on; no folders until added. */
export interface ToolSettings {
  readFile: boolean;
  listFolder: boolean;
  calculator: boolean;
  currentTime: boolean;
  /** Run Python code in a locked box (P42). */
  runPython: boolean;
  /** P44: lets the AI ask for a picture from a cloud model (paid; every picture asks first and shows its cost). */
  makePicture: boolean;
  imageProvider: string;
  imageModel: string;
  folders: string[];
}

/** A cloud model that makes pictures (P44). Always paid; the description is sent to that provider. */
export interface ImageModel {
  /** The connection (`openai`, `gemini`, `openrouter`). */
  provider: string;
  providerLabel: string;
  model: string;
  name: string;
  /** For example "about $0.04". */
  cost: string;
  paid: boolean;
}

/** A file kept with a chat, read for showing or saving. */
export interface AttachmentData {
  name: string;
  mime: string;
  /** Base64. */
  data: string;
}

/** Speaking instead of typing (P43): turned into text on this computer, never sent to the cloud. */
export interface SpeechStatus {
  /** False on phones. */
  available: boolean;
  modelReady: boolean;
  modelBytes: number;
}

export type ConnectSupport = "yes" | "unconfirmed" | "no";

/** One coding app's card on Settings > Connect an app (P35). */
export interface ConnectApp {
  id: string;
  name: string;
  support: ConnectSupport;
  note: string;
  snippet: string | null;
  whereToPut: string | null;
  configPath: string | null;
  fileExists: boolean;
  canWrite: boolean;
  docUrls: string[];
}

export interface ConnectInfo {
  running: boolean;
  address: string;
  model: string;
  needsKey: boolean;
  apps: ConnectApp[];
}

export interface ConnectWriteResult {
  path: string;
  backup: string | null;
}

/** Sent as `onyx://chat` while an answer is written (batched, at most every 50 ms). */
export interface ChatEvent {
  chatId: string;
  messageId: string;
  delta: string;
  reasoningDelta: string;
  done: boolean;
  stats: MessageStats | null;
  error: ApiErrorShape | null;
  /** A tool card update (P33). */
  tool?: ToolEvent | null;
  /** Which answer of a comparison this belongs to: 0 is the chat's own model, 1 the one compared with (P36). */
  side?: number | null;
}

export interface ApiErrorShape {
  code: string;
  message: string;
  fix: string | null;
  /** The engine's own words when Your AI refused or stopped an answer; shown only behind "Show details". */
  details?: string | null;
  /** `low-memory`: the programs using the most memory right now, largest first. */
  programs?: ProgramMemory[] | null;
}

/** A program (all its processes together) and the memory it uses, in GB to one decimal. */
export interface ProgramMemory {
  name: string;
  gb: number;
}

// ---- P15: cloud providers ----

export type ProviderKind = "openai" | "anthropic" | "gemini" | "openrouter" | "compat";

export interface ProviderConnection {
  id: string;
  kind: ProviderKind;
  label: string;
  baseUrl: string | null;
  connected: boolean;
}

/** Always paid and always sends data off this PC. */
export interface CloudModel {
  id: string;
  name: string;
  readsImages: boolean;
  paid: boolean;
  provider: string;
}

// ---- P14: this PC and other devices ----

export interface SharingStatus {
  enabled: boolean;
  port: number | null;
  devices: number;
  /** Paired devices may use this PC's cloud models (paid, with the owner's keys). Off until the owner allows it. */
  allowDevicesCloud: boolean;
  /** The AI was running when sharing changed: restart it so it picks up the sharing key. */
  restartAi: boolean;
}

export interface PairingInfo {
  code: string;
  expiresInSecs: number;
  fingerprint: string;
  /** The text inside the pairing QR code (`onyx://pair?…`); null when this PC's network address is unknown. */
  uri?: string | null;
  /** The QR code drawn as an SVG picture. */
  qrSvg?: string | null;
}

export interface PairedHost {
  address: string;
  fingerprint: string;
  hostName: string;
  deviceName: string;
}

export interface DeviceInfo {
  id: string;
  name: string;
  /** Seconds since 1970. */
  createdAt: number;
  lastSeen: number;
  /** "Can manage this PC": off for every new device; only the owner changes it, on this PC. */
  canManage: boolean;
}

/** A switch that changes the computer itself (start at sign-in without a window, the onyx command). */
export interface OsSwitch {
  /** False where this computer can't do it. */
  supported: boolean;
  enabled: boolean;
  /** Already there without Onyx Studio doing anything (the onyx command from a .deb package): no switch is shown. */
  builtIn?: boolean;
  /** Plain words about why it isn't available, when it isn't (or that it is already there). */
  note: string | null;
}

export interface FoundHost {
  name: string;
  /** `ip:port`, ready for `pairWithHost`. */
  address: string;
  /** Start of the certificate fingerprint the host announced; pairing refuses if the PC answering differs. */
  fingerprint?: string | null;
}

export type TransportMode = "local" | "remote";

// ---- P18: app updates ----

export type AppUpdateStatus = "upToDate" | "available" | "notSetUp" | "error";

/** What a check for a newer Onyx Studio found. */
export interface UpdateCheck {
  status: AppUpdateStatus;
  version: string | null;
  /** Release notes ("What's new"). */
  notes: string | null;
  /** False on the .deb install, which cannot update itself: link to the release page instead. */
  canInstall: boolean;
  message: string | null;
}

export interface UpdateSettings {
  /** Check for app updates automatically (on start and daily). */
  autoCheck: boolean;
}

// ---- P17: Basalt updates ----

export type UpdateStatus = "up-to-date" | "ready" | "not-tested";

export interface UpdateState {
  /** This PC runs Basalt itself (false on a client). */
  applicable: boolean;
  autoCheck: boolean;
  current: string | null;
  latest: string | null;
  status: UpdateStatus;
  notes: string | null;
  notesUrl: string | null;
  /** The older version kept for "Go back" (or the person's own Basalt). */
  previous: string | null;
  /** P29: the Basalt in use is the person's own; updates are installed beside it. */
  adopted?: boolean;
  lastChecked: number | null;
  /** The new version was checked by Basalt's health check only; its first real start is watched. */
  unverified: boolean;
  /** That first start failed: offer to go back. */
  startFailed: boolean;
}

export interface UpdateResult {
  ok: boolean;
  version: string;
  message: string;
  details: string[];
}

// ---- P29: use the Basalt and models already on this PC ----

export interface BasaltCandidate {
  dir: string;
  exe: string;
  via: "path" | "home" | "chosen";
}

export interface FoundModel {
  id: string;
  name: string;
  files: string[];
  size: number;
  /** Set only for an exact match with the catalog. */
  catalogId: string | null;
}

export interface ModelFolderFound {
  folder: string;
  models: FoundModel[];
}

export interface ScanResult {
  basalt: BasaltCandidate[];
  modelFolders: ModelFolderFound[];
  incomplete: boolean;
}

export type AdoptOutcome =
  | { kind: "adopted"; version: string; path: string }
  | { kind: "out-of-range"; version: string; older: boolean }
  | { kind: "needs-parts"; version: string; missing: string[]; path: string }
  | { kind: "not-ready"; version: string; problem: string }
  | { kind: "not-usable"; message: string };

// ---- P28: model details and speed sharing ----

/** One version (pack) of a model with its fit for this PC. Maps to `get_pack_fits`. */
export interface PackFit {
  file: string;
  quant: string;
  totalSize: number;
  fit: Fit;
  /** The version Onyx Studio would pick for this PC. */
  recommended: boolean;
}

export interface HfInfo {
  repo: string;
  downloads: number | null;
  likes: number | null;
  lastModified: string | null;
  license: string | null;
  parameters: number | null;
  baseModel: string | null;
  task: string | null;
  abilities: Ability[];
}

/** Hugging Face's facts and model card. Maps to `get_hf_details`. */
export interface HfDetails {
  info: HfInfo | null;
  /** Markdown; always passed through the safe renderer before it is shown. */
  card: string | null;
  fetchedAt: number;
  /** An older copy, because Hugging Face couldn't be reached. */
  stale: boolean;
}

/** A finished community benchmark: Basalt's row as it wrote it. */
export interface BenchEntry {
  row: Record<string, unknown>;
  id: string;
  model: string;
  submitter: string;
  decodeTps: number;
  prefill16kTps: number;
  prefill64kTps: number;
}

export type BenchOutcome = { kind: "done"; entry: BenchEntry } | { kind: "refused"; message: string };

/** What the Share step needs. Maps to `prepare_bench_share`. */
export interface BenchShare {
  fileName: string;
  path: string;
  /** The exact text that becomes public. */
  contents: string;
  /** GitHub's new-file page in Basalt's repository, with the name and contents filled in. */
  newFileUrl: string;
}

// ---- P34: MCP connections ----

export type McpKind = "stdio" | "http";
export type McpStatus = "not-checked" | "ready" | "running" | "error" | "changed";

export interface McpToolInfo {
  /** The name shown and used by the AI: letters, digits, `_`, `.` and `-` only. */
  name: string;
  /** The name the connection itself uses, when `name` had other characters replaced. */
  originalName?: string | null;
  description: string;
  inputSchema: unknown;
  /** "Allow without asking" for this tool; off means "Ask every time" (the default). */
  allowWithoutAsking: boolean;
}

/** A saved connection. Secrets are never part of it. */
export interface McpServer {
  id: string;
  name: string;
  enabled: boolean;
  kind: McpKind;
  command: string;
  args: string[];
  envNames: string[];
  url: string;
  hasToken: boolean;
  tools: McpToolInfo[];
  status: McpStatus;
  error: string | null;
  /** Exactly what runs (or the address), shown before and after adding. */
  commandLine: string;
  /** The full text to confirm again: the command plus the names of its secret settings. */
  confirmLine?: string;
  /** The saved file no longer matches what you confirmed: the connection is off until you confirm it again. */
  changedOutside?: boolean;
  /** Something to check about the address (for example a key in it). */
  warning?: string | null;
  /** Tools that were left out when the connection was checked, and why. */
  toolsNote?: string | null;
}

export interface McpEnvVar {
  name: string;
  value: string;
}

export interface NewMcpServer {
  name: string;
  kind: McpKind;
  command: string;
  args: string[];
  env: McpEnvVar[];
  url: string;
  token?: string | null;
  /** What the person was shown (the command line, then the names of the secret settings); it has to match. */
  confirmedCommand: string;
  /** The person typed a setting name that can change which programs run (such as PATH) and ticked the warning. */
  allowRiskyEnv?: boolean;
}

/** A connection found in an mcp.json, checked but not added. */
export interface McpImportCandidate {
  name: string;
  kind: McpKind;
  command: string;
  args: string[];
  env: McpEnvVar[];
  url: string;
  token: string | null;
  commandLine: string;
  /** What the person confirms: the command line, then the names of the secret settings. */
  confirmLine?: string;
  /** Setting names that can change which programs run; they are not imported. */
  riskyEnv?: string[];
  /** Something to check about the address (for example a key in it). */
  warning?: string | null;
  /** Why it can't be added. */
  problem: string | null;
}

export interface McpSummary {
  servers: number;
  tools: number;
}

// ---- P36: answer format and compare ----

export type AnswerFormatMode = "text" | "json" | "schema";

export interface AnswerFormat {
  mode: AnswerFormatMode;
  /** The JSON Schema text (kept while another mode is chosen). */
  schema: string;
}

export interface CompareAnswer {
  /** 0 is the chat's own model, 1 the one compared with. */
  side: number;
  model: ModelRef;
  message: Message | null;
  error: ApiErrorShape | null;
}

export interface CompareOutcome {
  userMessageId: string;
  answers: CompareAnswer[];
}

// ---- P37: find and tidy models ----

/** One repository found by "Search Hugging Face" (it holds Basalt model files). */
export interface HfSearchResult {
  /** The id the model gets in the Models list. */
  modelId: string;
  repo: string;
  uploader: string;
  downloads: number | null;
  likes: number | null;
  lastModified: string | null;
  packs: Pack[];
  /** Not one of Basalt's own or an Onyx pick: "Community upload · not checked by Onyx Studio". */
  community: boolean;
}

export type ModelUpdateStatus = "available" | "downloading" | "testing" | "failed";

/** A downloaded model with a newer version on Hugging Face. */
export interface ModelUpdate {
  modelId: string;
  repo: string;
  firstFile: string;
  newPack: Pack;
  detectedAt: number;
  status: ModelUpdateStatus;
  message: string | null;
}

export interface ModelUpdates {
  checkedAt: number | null;
  updates: ModelUpdate[];
}

export type CleanupKind = "unused-model" | "old-basalt" | "partial-download" | "cache";

/** One row of Settings › This computer › Free up space. */
export interface CleanupItem {
  id: string;
  kind: CleanupKind;
  title: string;
  detail: string;
  size: number;
  /** Unix seconds (models only). */
  lastUsed: number | null;
  /** The sentence the confirm shows: exactly what will be deleted. */
  confirm: string;
}

// ---- P39: several models at once ----

export interface RouterMember {
  id: string;
  name: string;
  /** The name Basalt reports for it; chats ask for the model by this name. */
  alias: string;
  gpu: number;
}

export interface RouterSleeper {
  id: string;
  name: string;
  alias: string;
  why: string;
  parkedInRam: boolean;
  canRun: boolean;
}

/** What the memory planner says about the chosen models together. */
export interface RouterPlan {
  fitsTogether: boolean;
  ready: RouterMember[];
  sleeping: RouterSleeper[];
  maxLoaded: number;
  parkMib: number;
  message: string;
}

export interface RouterSettings {
  enabled: boolean;
  /** Model ids as in the Models list, first = the one the AI starts with. */
  models: string[];
  plan: RouterPlan | null;
}

// ---- P38: more speed ----

export interface CardLine {
  index: number;
  name: string;
  vramMib: number;
  supported: boolean;
}

export interface GpuOptions {
  cards: CardLine[];
  /** "Use all graphics cards" is offered (two or more RTX 50-series cards). */
  offer: boolean;
  /** Basalt's `--gpu` value for the usable cards ("0,1"). */
  gpu: string;
  explanation: string;
}

export interface MoreSpeedInfo {
  gpus: GpuOptions;
  /** The cards in the settings ("" = one card). */
  gpu: string;
  gpuMode: string;
  maxRunning: number;
  suggestedRequests: number;
  pairedDevices: number;
  codingApp: boolean;
}

export type GpuModeId = "peer" | "split" | "pool";

export interface GpuModePreview {
  mode: GpuModeId;
  title: string;
  plain: string;
  available: boolean;
  fit: Fit | null;
  unavailableWhy: string;
  recommended: boolean;
}

export interface ConcurrencyPreview {
  requests: number;
  extraBytes: number;
  badge: FitBadge;
  sentence: string;
}

export interface TuneTrial {
  label: string;
  key: string;
  value: unknown;
  tokensPerSecond: number | null;
  passesPlanner: boolean;
  kept: boolean;
}

export interface TuneChange {
  key: string;
  value: unknown;
  plain: string;
}

export interface TuneResult {
  model: string;
  beforeTokensPerSecond: number;
  afterTokensPerSecond: number;
  faster: boolean;
  trials: TuneTrial[];
  changes: TuneChange[];
}

export interface KeptTune {
  result: TuneResult;
  before: Record<string, unknown>;
}

export interface UndoReport {
  model: string;
  restored: string[];
  /** Left as they are now: changed after Keep wrote them. */
  keptChanged: string[];
  message: string;
}

export interface TuneState {
  pending: TuneResult | null;
  kept: KeptTune | null;
}

// ---- P42: Python sandbox ----

/** The PC asks the screen that approved a Python card to run the code (`onyx://sandbox-run`). */
export interface SandboxRequest {
  chatId: string;
  callId: string;
  code: string;
  /** True when a folder was picked for this chat (its files are fetched with `sandboxInputFiles`). */
  hasFolder: boolean;
  /** SHA-256 (hex) of the secret of the screen that allowed the card: only that screen runs it. */
  runner: string;
}

export interface SandboxFile {
  path: string;
  dataBase64: string;
}

export interface SandboxImage {
  name: string;
  dataBase64: string;
}

/** What the screen sends back to the PC. */
export interface SandboxResult {
  stdout: string;
  stderr: string;
  error: string | null;
  images: SandboxImage[];
  /** Names only: the files themselves stay on the screen, offered as downloads. */
  outputFiles: string[];
}

export interface SandboxFolderInfo {
  name: string;
  files: number;
  bytes: number;
}
