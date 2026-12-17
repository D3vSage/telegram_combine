export type Meta = { project: string; folder: string; tags: string; color: string; note: string; history: string[] };
export type Filter = { project: string; folder: string; tag: string };
export type Preset = { project: string; module: string; name: string; data: object; pinned: boolean };
export type Workspace = {
  projects: string[];
  accounts: Record<string, Meta>;
  filter: Filter;
  saved: Record<string, Filter>;
  presets: Preset[];
};
export const emptyFilter: Filter = { project: "", folder: "", tag: "" };
export const initial: Workspace = { projects: [], accounts: {}, filter: emptyFilter, saved: {}, presets: [] };

export function parseWorkspace(raw: string): Workspace {
  const data = JSON.parse(raw);
  if (!data || !Array.isArray(data.projects) || !Array.isArray(data.presets) ||
      !data.accounts || !data.saved || typeof data.filter?.project !== "string") {
    throw new Error("Invalid workspace");
  }
  return data;
}

export function matches(meta: Meta | undefined, filter: Filter) {
  const { project, folder, tag } = filter;
  return (!project || meta?.project === project) &&
    (!folder || meta?.folder === folder || meta?.folder.startsWith(folder + "/")) &&
    (!tag || meta?.tags.split(",").some(value => value.trim().toLowerCase() === tag.toLowerCase()));
}

// Presets are deliberately limited to typed options. No file names, content,
// account IDs, arbitrary text, credentials or account-changing switches.
const choices = new Set(["all", "groups", "users", "channels", "usernames", "links", "unic",
  "telethon", "pyrogram", "tdata", "tdata_zip", "standard", "custom", "aggressive", "ru", "en"]);
export function pickOptions(template: object, source: object) {
  const options: Record<string, boolean | string | number> = {};
  for (const [key, example] of Object.entries(template)) {
    if (!Object.prototype.hasOwnProperty.call(source, key) || /token|secret|pass|key|session|proxy|phone|seed|auth|twofa|delete|claim|remove|revoke|payment|endpoint|email|^id$|^__/i.test(key)) continue;
    const value = (source as Record<string, unknown>)[key];
    if (typeof value !== typeof example) continue;
    if (typeof value === "boolean" || (typeof value === "number" && Number.isFinite(value) && value >= 0 && value <= 1e9) ||
        (typeof value === "string" && /^(mode|outputType|distribution|fromFormat|toFormat|registrationLanguage)$/.test(key) && choices.has(value))) {
      options[key] = value;
    }
  }
  return options;
}

export type Checks = {
  ids: string[]; completed: string[]; failures: Record<string, string>; threads: number;
  restrictions: boolean; aging: boolean; two_fa: boolean;
};
export function retryIds(checks: Checks) {
  const done = new Set(checks.completed);
  return checks.ids.filter(id => !done.has(id) || Object.prototype.hasOwnProperty.call(checks.failures, id));
}

export function csv(rows: string[][]) {
  return "\ufeff" + rows.map(row => row.map(value => {
    const safe = /^[\s]*[=+@-]/.test(value) ? "'" + value : value;
    return '"' + safe.replace(/"/g, '""') + '"';
  }).join(",")).join("\r\n");
}
