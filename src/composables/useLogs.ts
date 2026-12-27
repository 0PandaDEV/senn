import { follow as tail } from "./useFollow.js";
import { escapeHtml, stripAnsi } from "./useStream.js";
import { formatAbs } from "./useTimeRange.js";

const MAX_LINES = 5000;
const MORE = 500;
const PALETTE = ["#6cc4a1", "#e0a458", "#7aa7e0", "#d98fb4", "#b5c46c", "#c58ae0", "#6ccbd9", "#e07a6c"];

function hue(label: string): string {
  let hash = 0;
  for (const ch of label) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
  return PALETTE[hash % PALETTE.length] ?? "#999";
}

const ERR = /\b(ERROR|ERR|FATAL|PANIC|CRITICAL|CRIT|EMERG|EXCEPTION)\b|\[(error|err|fatal|crit|emerg|alert)\]|\blevel=(error|err|fatal|crit)|(^|\s)(error|panic|fatal):/;
const WARN = /\b(WARN|WARNING)\b|\[(warn|warning)\]|\blevel=warn|(^|\s)warning:/;

function level(text: string): string {
  if (ERR.test(text)) return "err";
  if (WARN.test(text)) return "warn";
  return "";
}

const LEVEL_KEYS = ["level", "lvl", "severity", "log.level"];
const MSG_KEYS = ["msg", "message", "event"];
const TIME_KEYS = ["ts", "time", "timestamp", "@timestamp", "t"];

function levelOf(value: string): string {
  const v = value.toLowerCase();
  if (/^(err|error|fatal|panic|crit|critical|alert|emerg)/.test(v)) return "err";
  if (/^warn/.test(v)) return "warn";
  return "";
}

function scalar(value: unknown): string {
  if (typeof value === "string") return value;
  return JSON.stringify(value);
}

function structured(text: string): { cls: string; html: string } | null {
  const trimmed = text.trim();
  if (!trimmed.startsWith("{") || !trimmed.endsWith("}")) return null;
  let data: Record<string, unknown>;
  try {
    const parsed = JSON.parse(trimmed);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return null;
    data = parsed as Record<string, unknown>;
  } catch {
    return null;
  }
  const take = (keys: string[]) => {
    for (const k of keys) {
      if (k in data && data[k] !== null && typeof data[k] !== "object") {
        const v = scalar(data[k]);
        delete data[k];
        return v;
      }
    }
    return "";
  };
  const lvl = take(LEVEL_KEYS);
  const msg = take(MSG_KEYS);
  take(TIME_KEYS);
  const name = typeof data.logger === "string" ? data.logger : "";
  if (name) delete data.logger;
  const cls = levelOf(lvl);
  let html = "";
  if (lvl) html += `<span class="lvl ${cls}">${escapeHtml(lvl.toLowerCase())}</span>`;
  if (name) html += `<span class="logger">${escapeHtml(name)}</span>`;
  if (msg) html += `<span class="msg">${highlight(msg)}</span>`;
  const rest = Object.entries(data)
    .map(([k, v]) => `<span class="kv"><i>${escapeHtml(k)}=</i>${highlight(scalar(v))}</span>`)
    .join(" ");
  if (rest) html += rest;
  return { cls, html };
}

const MONTH = "(?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)";
const TOKENS: [string, string][] = [
  ["url", String.raw`\b(?:https?|wss?|ftp|tcp|udp|unix):\/\/[^\s"'<>\`)\]]+`],
  ["time", String.raw`\b\d{4}[-/]\d\d[-/]\d\d(?:[T ]\d\d:\d\d(?::\d\d(?:[.,]\d+)?)?(?:Z|[+-]\d\d:?\d\d)?)?\b|\b\d{1,2} ${MONTH} \d{4}(?: \d\d:\d\d:\d\d(?:\.\d+)?)?|\b${MONTH} +\d{1,2} \d\d:\d\d:\d\d\b|\b\d\d:\d\d:\d\d(?:[.,]\d+)?\b`],
  ["err", String.raw`\b(?:ERROR|ERR|FATAL|PANIC|CRITICAL|CRIT|EMERG|ALERT|EXCEPTION|FAIL(?:ED|URE)?)\b|\[(?:error|err|fatal|crit|emerg|alert)\]|\b(?:error|panic|fatal):|(?<=^|\t|\s{2})(?:error|fatal|panic)(?=\t|\s{2}|$)`],
  ["warn", String.raw`\b(?:WARN(?:ING)?)\b|\[(?:warn|warning)\]|\bwarning:|(?<=^|\t|\s{2})warn(?:ing)?(?=\t|\s{2}|$)`],
  ["info", String.raw`\b(?:INFO|NOTICE)\b|\[(?:info|notice)\]|(?<=^|\t|\s{2})(?:info|notice)(?=\t|\s{2}|$)`],
  ["debug", String.raw`\b(?:DEBUG|TRACE|VERBOSE)\b|\[(?:debug|trace)\]|(?<=^|\t|\s{2})(?:debug|trace)(?=\t|\s{2}|$)`],
  ["str", String.raw`"(?:[^"\\]|\\.)*"|\`[^\`]*\``],
  ["path", String.raw`(?<=^|[\s=(])(?:\.{0,2}\/[\w.@+-]+)+\/?`],
];
const PATTERN = new RegExp(TOKENS.map(([name, re]) => `(?<${name}>${re})`).join("|"), "g");

function highlight(text: string): string {
  let html = "";
  let last = 0;
  for (const match of text.matchAll(PATTERN)) {
    const at = match.index!;
    if (!match[0]) continue;
    const name = Object.entries(match.groups!).find(([, v]) => v !== undefined)?.[0] ?? "";
    html += escapeHtml(text.slice(last, at));
    const lead = name === "time" && /^(?:\d+:[A-Z]\s)?$/.test(text.slice(0, at));
    html += `<span class="hl-${name}${lead ? " lead" : ""}">${escapeHtml(match[0])}</span>`;
    last = at + match[0].length;
  }
  return html + escapeHtml(text.slice(last));
}

const ZONED = /\b\d{4}-\d\d-\d\d[T ]\d\d:\d\d:\d\d(?:[.,]\d+)?(?:Z|[+-]\d\d:?\d\d)(?!\d)|\b\d\d\/[A-Z][a-z]{2}\/\d{4}:\d\d:\d\d:\d\d [+-]\d{4}\b/g;

function localTime(value: string): string {
  const iso = value
    .replace(/^(\d\d)\/(\w{3})\/(\d{4}):(\S+) (\S+)$/, "$1 $2 $3 $4 $5")
    .replace(/^(\d{4}-\d\d-\d\d) /, "$1T")
    .replace(/,/, ".")
    .replace(/(\.\d{3})\d+/, "$1");
  const at = Date.parse(iso);
  return Number.isNaN(at) ? value : formatAbs(Math.floor(at / 1000));
}

export function logRow(stamp: string, label: string, text: string): HTMLElement {
  const row = document.createElement("div");
  text = text.replace(ZONED, localTime);
  const parsed = structured(text);
  row.className = `log ${parsed ? parsed.cls : level(text)}`;
  row.innerHTML =
    `<span class="time">${stamp ? `<span class="date">${escapeHtml(stamp.slice(0, 11))}</span>${escapeHtml(stamp.slice(11))}` : ""}</span>` +
    (label ? `<span class="source" style="--src:${hue(label)}">${escapeHtml(label)}</span>` : "") +
    `<span class="message${parsed ? " json" : ""}">${parsed ? parsed.html : highlight(text)}</span>`;
  return row;
}

type Viewer = { stop(): void; el: HTMLElement };
const viewers = new Set<Viewer>();

function mount(el: HTMLElement) {
  el.dataset.bound = "1";
  const url = el.dataset.logs!;
  const multi = el.hasAttribute("data-multi");
  el.classList.add("logs");
  el.innerHTML = `
    <div class="logs-bar">
      <input type="search" class="logs-filter" placeholder="Filter" aria-label="Filter">
      <button type="button" class="button logs-older">Load older</button>
      <label class="check inline"><input type="checkbox" class="logs-follow" checked><span>Follow</span></label>
      <label class="check inline"><input type="checkbox" class="logs-time" checked><span>Time</span></label>
      <span class="logs-status muted"></span>
    </div>
    <div class="logs-body" tabindex="0"></div>`;
  const body = el.querySelector<HTMLElement>(".logs-body")!;
  const filter = el.querySelector<HTMLInputElement>(".logs-filter")!;
  const follow = el.querySelector<HTMLInputElement>(".logs-follow")!;
  const time = el.querySelector<HTMLInputElement>(".logs-time")!;
  const status = el.querySelector<HTMLElement>(".logs-status")!;
  const older = el.querySelector<HTMLButtonElement>(".logs-older")!;
  let widest = 0;
  body.classList.toggle("hide-time", !time.checked);

  let source: EventSource;
  let retry = 0;
  let stale = false;
  const build = (data: string) => {
    let text = stripAnsi(data);
    let label = "";
    if (multi && !/^\d{4}-\d\d-\d\dT/.test(text)) {
      const tab = text.indexOf("\t");
      if (tab !== -1) {
        label = text.slice(0, tab);
        text = text.slice(tab + 1);
      }
    }
    let at = "";
    let stamp = "";
    const space = text.indexOf(" ");
    if (space > 20 && /^\d{4}-\d\d-\d\dT/.test(text)) {
      at = text.slice(0, space);
      stamp = localTime(at);
      text = text.slice(space + 1);
    }
    if (label && label.length > widest && widest < 20) {
      widest = Math.min(20, label.length);
      body.style.setProperty("--src-w", `${widest}ch`);
    }
    const row = logRow(stamp, label, text);
    row.dataset.at = at;
    row.dataset.from = label;
    const needle = filter.value.trim().toLowerCase();
    if (needle && !row.textContent!.toLowerCase().includes(needle)) row.hidden = true;
    return row;
  };
  const onLine = (event: Event) => {
    if (status.textContent !== "live") status.textContent = "live";
    if (stale) {
      stale = false;
      body.replaceChildren();
    }
    body.appendChild(build((event as MessageEvent<string>).data));
    while (body.childElementCount > MAX_LINES) body.firstElementChild?.remove();
  };

  const address = new URL(url, location.origin);
  let asked = Number(address.searchParams.get("tail") ?? 200);
  let history: EventSource | null = null;
  const loadOlder = () => {
    asked = Math.min(MAX_LINES, asked + MORE);
    address.searchParams.set("tail", String(asked));
    address.searchParams.set("follow", "0");
    const found: HTMLElement[] = [];
    const pull = new EventSource(address);
    history = pull;
    older.disabled = true;
    end.set(false);
    const done = () => {
      pull.close();
      history = null;
      older.disabled = false;
    };
    pull.addEventListener("line", (event) => found.push(build((event as MessageEvent<string>).data)));
    pull.addEventListener("error", done);
    pull.addEventListener("end", () => {
      done();
      found.sort((a, b) => a.dataset.at!.localeCompare(b.dataset.at!));
      const newest = new Map(found.map((row) => [row.dataset.from, row.dataset.at!]));
      const later = ([...body.children] as HTMLElement[]).filter((row) => row.dataset.at! > (newest.get(row.dataset.from) ?? ""));
      const merged = [...found, ...later].slice(-MAX_LINES);
      const gained = merged.length - body.childElementCount;
      older.hidden = gained <= 0 || asked >= MAX_LINES;
      if (gained <= 0) return;
      const below = body.scrollHeight - body.scrollTop;
      body.replaceChildren(...merged);
      body.scrollTop = body.scrollHeight - below;
    });
  };
  const connect = () => {
    source = new EventSource(url);
    source.addEventListener("open", () => {
      status.textContent = body.childElementCount ? "live" : "live, no output yet";
      stale = true;
    });
    source.addEventListener("line", onLine);
    source.addEventListener("end", reconnect);
    source.addEventListener("error", () => {
      if (source.readyState === EventSource.CLOSED) reconnect();
      else status.textContent = "reconnecting";
    });
  };
  const reconnect = () => {
    source.close();
    status.textContent = "reconnecting";
    clearTimeout(retry);
    retry = window.setTimeout(connect, 3000);
  };
  status.textContent = "connecting";
  connect();

  filter.addEventListener("input", () => {
    const needle = filter.value.trim().toLowerCase();
    for (const row of body.children) {
      (row as HTMLElement).hidden = !!needle && !row.textContent!.toLowerCase().includes(needle);
    }
    end.snap();
  });
  time.addEventListener("change", () => body.classList.toggle("hide-time", !time.checked));
  older.addEventListener("click", loadOlder);
  const end = tail(body, (value) => (follow.checked = value));
  follow.addEventListener("change", () => end.set(follow.checked));

  viewers.add({
    el,
    stop() {
      clearTimeout(retry);
      source.close();
      history?.close();
    },
  });
}

function scan() {
  for (const v of [...viewers]) {
    if (!v.el.isConnected) {
      v.stop();
      viewers.delete(v);
    }
  }
  for (const el of document.querySelectorAll<HTMLElement>("[data-logs]:not([data-bound])")) {
    if (!el.closest("[hidden]")) mount(el);
  }
}

new MutationObserver(scan).observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["hidden"] });
document.addEventListener("senn:tab", scan);
scan();

