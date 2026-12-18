// Just enough of Node for the optional smoke test (smoke.test.ts); the app itself never uses Node.
declare module "node:fs" {
  export function existsSync(path: string): boolean;
}
declare module "node:path" {
  export function resolve(...parts: string[]): string;
}
declare module "node:url" {
  export function pathToFileURL(path: string): { href: string };
}
declare const process: { cwd(): string };
declare module "node:crypto" {
  export function createHash(algorithm: string): { update(data: string): { digest(encoding: "hex"): string } };
}
