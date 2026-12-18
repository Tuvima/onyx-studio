import type { RouterSettings } from "../lib/api";

/** What the model picker needs to know about a model the PC keeps ready (P39). */
export interface KeptModel {
  /** The name Basalt reports for it: chats ask for the model by this name. */
  alias: string;
  /** Loaded now (true) or asleep until picked (false). */
  ready: boolean;
}

/** The names the planner knows a local model by: its catalog id, or its file name without `.basalt`. */
export function plannerIds(m: { catalogId: string | null; file: string }): string[] {
  return [m.catalogId, m.file.replace(/\.basalt$/i, "")].filter((x): x is string => !!x);
}

/** The router entry for a local model, or null when "Keep more than one model ready" is off, the AI isn't up, or it isn't one of them. */
export function routerStatusOf(router: RouterSettings | undefined, m: { id: string; catalogId: string | null; file: string }, serverUp: boolean): KeptModel | null {
  if (!router?.enabled || !router.plan || !serverUp || !router.models.includes(m.id)) return null;
  const ids = plannerIds(m);
  const ready = router.plan.ready.find((r) => ids.includes(r.id));
  if (ready) return { alias: ready.alias, ready: true };
  const sleeper = router.plan.sleeping.find((r) => ids.includes(r.id) && r.canRun);
  return sleeper ? { alias: sleeper.alias, ready: false } : null;
}

/** Every name a kept model answers to (used to tell a router pick from an ordinary local model id). */
export function routerAliases(router: RouterSettings | undefined): string[] {
  if (!router?.enabled || !router.plan) return [];
  return [...router.plan.ready.map((m) => m.alias), ...router.plan.sleeping.filter((m) => m.canRun).map((m) => m.alias)];
}

/** Why two PC models can't be compared (the same words Onyx Studio's chat service uses). */
export const COMPARE_LOCAL_REFUSAL = "Comparing two models on this PC needs both ready on separate graphics cards (Settings › Advanced › Keep more than one model ready).";

/** Whether the PC keeps both models loaded at once, each on its own graphics card (what two PC models need to be compared). */
export function bothReadyOnSeparateCards(router: RouterSettings | undefined, a: string, b: string): boolean {
  if (!router?.enabled || !router.plan || !a || !b) return false;
  const find = (name: string) => router.plan?.ready.find((m) => m.alias === name || m.id === name);
  const [x, y] = [find(a), find(b)];
  return !!x && !!y && x.gpu !== y.gpu;
}
