import { follow as tail } from "./useFollow.js";
import { apiError, escapeHtml, stripAnsi } from "./useStream.js";
import { formatAbs } from "./useTimeRange.js";

const MAX_LINES = 5000;
export const SOURCE_WIDTH = 48;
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
  const parts: string[] = [];
  if (lvl) parts.push(`<span class="lvl ${cls}">${escapeHtml(lvl.toLowerCase())}</span>`);
  if (name) parts.push(`<span class="logger">${escapeHtml(name)}</span>`);
  if (msg) parts.push(`<span class="msg">${highlight(msg)}</span>`);
  for (const [k, v] of Object.entries(data)) parts.push(`<span class="kv"><i>${escapeHtml(k)}=</i>${highlight(scalar(v))}</span>`);
  return { cls, html: parts.join(" ") };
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

document.addEventListener("click", (event) => {
  const row = (event.target as Element).closest?.(".logs-body > .log");
  if (!row || getSelection()?.isCollapsed === false) return;
  if (!row.classList.toggle("open")) return;
  const pin = row.closest(".logs")?.querySelector<HTMLInputElement>(".logs-follow");
  if (!pin?.checked) return;
  pin.checked = false;
  pin.dispatchEvent(new Event("change", { bubbles: true }));
});

const exact = (at: string) => at.replace(/(?:\.(\d+))?Z$/, (_, fraction = "") => `.${fraction.padEnd(9, "0")}Z`);

type Stored = { full: boolean; lines: { _time: string; _msg: string }[] };
type Viewer = { stop(): void; el: HTMLElement };
const viewers = new Set<Viewer>();

function mount(el: HTMLElement) {
  el.dataset.bound = "1";
  const url = el.dataset.logs!;
  const multi = el.hasAttribute("data-multi");
  const store = el.dataset.store;
  for (const v of viewers) {
    if (v.el !== el) continue;
    v.stop();
    viewers.delete(v);
  }
  const life = new AbortController();
  const { signal } = life;
  const body = el.querySelector<HTMLElement>(".logs-body")!;
  const filter = el.querySelector<HTMLInputElement>(".logs-filter")!;
  const follow = el.querySelector<HTMLInputElement>(".logs-follow")!;
  const time = el.querySelector<HTMLInputElement>(".logs-time")!;
  const status = el.querySelector<HTMLElement>(".logs-status")!;
  const older = el.querySelector<HTMLButtonElement>(".logs-older")!;
  let widest = 0;
  body.classList.toggle("hide-time", !time.checked);

  let primed = false;
  let catching = false;
  let source: EventSource;
  let retry = 0;
  let stale = false;
  let seen = "";
  let fed = false;
  let drained = false;
  const make = (at: string, label: string, text: string) => {
    if (label && label.length > widest && widest < SOURCE_WIDTH) {
      widest = Math.min(SOURCE_WIDTH, label.length);
      body.style.setProperty("--src-w", `${widest}ch`);
    }
    const row = logRow(at && localTime(at), label, text.replaceAll("\r", ""));
    row.dataset.at = exact(at);
    row.dataset.from = label;
    const needle = filter.value.trim().toLowerCase();
    if (needle && !row.textContent!.toLowerCase().includes(needle)) row.hidden = true;
    return row;
  };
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
    const space = text.indexOf(" ");
    if (space > 20 && /^\d{4}-\d\d-\d\dT/.test(text)) {
      at = text.slice(0, space);
      text = text.slice(space + 1);
    }
    return make(at, label, text);
  };
  const shown = (row: HTMLElement) =>
    [...body.querySelectorAll<HTMLElement>(`[data-at="${row.dataset.at}"]`)].some((other) => other.textContent === row.textContent);
  const oldest = () => body.querySelector<HTMLElement>('[data-at]:not([data-at=""])')?.dataset.at ?? "";
  const newest = () => [...body.children].map((row) => (row as HTMLElement).dataset.at!).findLast(Boolean) ?? "";
  const onLine = (event: Event) => {
    if (status.textContent !== "live") status.textContent = "live";
    const row = build((event as MessageEvent<string>).data);
    if (stale && primed) {
      stale = false;
      primed = false;
      catching = true;
    }
    if (stale) {
      stale = false;
      catching = false;
      const last = newest();
      seen = !multi && row.dataset.at && row.dataset.at <= last ? last : "";
      if (!seen && (multi || fed)) {
        body.replaceChildren();
        drained = false;
        older.hidden = false;
      }
    }
    fed = true;
    if (catching && row.dataset.at && shown(row)) return;
    if (seen && row.dataset.at) {
      const at = row.dataset.at;
      if (at < seen || (at === seen && shown(row))) return;
      if (at > seen) seen = "";
    }
    body.appendChild(row);
    if (store && !follow.checked) return;
    while (body.childElementCount > MAX_LINES) {
      body.firstElementChild?.remove();
      drained = false;
      older.hidden = false;
    }
  };

  const address = new URL(url, location.origin);
  let asked = Number(address.searchParams.get("tail") ?? 200);
  let history: EventSource | null = null;
  const pull = (tail: number) =>
    new Promise<HTMLElement[] | null>((resolve) => {
      const from = new URL(address);
      from.searchParams.set("tail", String(tail));
      from.searchParams.set("follow", "0");
      const found: HTMLElement[] = [];
      const stream = new EventSource(from);
      history = stream;
      const done = (rows: HTMLElement[] | null) => {
        stream.close();
        history = null;
        resolve(rows);
      };
      stream.addEventListener("line", (event) => found.push(build((event as MessageEvent<string>).data)));
      stream.addEventListener("error", () => done(null));
      stream.addEventListener("end", () => done(found));
    });
  const growTail = async () => {
    asked = Math.min(MAX_LINES, asked + MORE);
    end.set(false);
    const found = await pull(asked);
    if (!found) return;
    found.sort((a, b) => a.dataset.at!.localeCompare(b.dataset.at!));
    const latest = new Map(found.map((row) => [row.dataset.from, row.dataset.at!]));
    const later = ([...body.children] as HTMLElement[]).filter((row) => row.dataset.at! > (latest.get(row.dataset.from) ?? ""));
    const merged = [...found, ...later].slice(-MAX_LINES);
    const gained = merged.length - body.childElementCount;
    older.hidden = gained <= 0 || asked >= MAX_LINES;
    if (gained <= 0) return;
    const below = body.scrollHeight - body.scrollTop;
    body.replaceChildren(...merged);
    body.scrollTop = body.scrollHeight - below;
  };
  const page = async () => {
    const query = new URL(store!, location.origin);
    query.searchParams.set("from", "0");
    query.searchParams.set("limit", String(MORE));
    if (oldest()) query.searchParams.set("until", oldest());
    const response = await fetch(query);
    if (!response.ok) throw new Error(await apiError(response));
    return (await response.json()) as Stored;
  };
  const before = (rows: HTMLElement[]) => {
    const first = oldest();
    return rows.filter((row) => !first || row.dataset.at! < first || (row.dataset.at === first && !shown(row)));
  };
  const loadStored = async () => {
    end.set(false);
    let rows: HTMLElement[] = [];
    let failed = "";
    if (!drained) {
      try {
        const reply = await page();
        rows = before(reply.lines.map((line) => make(line._time, "", stripAnsi(line._msg))));
        drained = !reply.full || !rows.length;
      } catch (e) {
        failed = (e as Error).message;
      }
    }
    if (!rows.length) {
      const found = await pull(MAX_LINES);
      rows = before(found ?? []);
      older.hidden = !!found && !failed;
    }
    if (rows.length && status.textContent === "live, no output yet") status.textContent = "live";
    if (failed) status.textContent = failed;
    end.prepend(rows);
  };
  let loading = false;
  const loadOlder = async () => {
    if (loading || older.hidden) return;
    loading = true;
    older.disabled = true;
    await (store ? loadStored() : growTail());
    older.disabled = false;
    loading = false;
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
  const ready = [...body.querySelectorAll<HTMLElement>(".log")].map((row) =>
    make(row.dataset.at ?? "", row.dataset.from ?? "", row.querySelector(".message")?.textContent ?? ""),
  );
  if (ready.length) {
    body.replaceChildren(...ready);
    fed = true;
    primed = true;
  }
  status.textContent = "connecting";
  connect();

  filter.addEventListener("input", () => {
    const needle = filter.value.trim().toLowerCase();
    for (const row of body.children) {
      (row as HTMLElement).hidden = !!needle && !row.textContent!.toLowerCase().includes(needle);
    }
    end.snap();
  }, { signal });
  time.addEventListener("change", () => body.classList.toggle("hide-time", !time.checked), { signal });
  older.addEventListener("click", () => void loadOlder(), { signal });
  const end = tail(body, (value) => (follow.checked = value));
  if (store) {
    let top = 0;
    body.addEventListener("scroll", () => {
      if (body.scrollTop < top && body.scrollTop < body.clientHeight && !follow.checked) void loadOlder();
      top = body.scrollTop;
    }, { signal });
    body.addEventListener("wheel", (event) => {
      if (event.deltaY < 0 && body.scrollTop === 0) void loadOlder();
    }, { passive: true, signal });
  }
  follow.addEventListener("change", () => end.set(follow.checked), { signal });
  end.set(follow.checked);

  viewers.add({
    el,
    stop() {
      life.abort();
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

