import { Chart, formatValue } from "./useChart.js";
import type { Line, Point, Unit } from "./useChart.js";
import { follow } from "./useFollow.js";
import type { Follow } from "./useFollow.js";
import { logRow } from "./useLogs.js";
import { worldMap } from "./useMap.js";
import { apiError, escapeHtml, stripAnsi } from "./useStream.js";
import { TimePicker, formatAbs, isNow, resolve } from "./useTimeRange.js";
import type { RangeExpr, Refresh } from "./useTimeRange.js";

type Row = { _time: string; _msg: string; host: string; name: string; stack?: string; service?: string; source: string };
type Series = { metric: Record<string, string>; values: [number, string][] };
type Traffic = {
  from: number;
  to: number;
  step: number;
  classes: Series[];
  timing: Series[];
  volume: Series[];
  totals: Record<string, string> | null;
  tops: { key: string; title: string; items: { value: string; hits: string }[] }[];
};

const PAGE = 500;
const STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 21600, 43200, 86400];
const CLASSES: [string, string][] = [["1xx", "#c58ae0"], ["2xx", "#46c27f"], ["3xx", "#7aa7ff"], ["4xx", "#e3a857"], ["5xx", "#f0706d"]];

const seconds = () => Date.now() / 1000;

async function get<T>(path: string, params: Record<string, string>, signal: AbortSignal): Promise<T> {
  const response = await fetch(`${path}?${new URLSearchParams(params)}`, { signal, credentials: "same-origin" });
  if (!response.ok) throw new Error(await apiError(response));
  return (await response.json()) as T;
}

const COUNTRIES = new Intl.DisplayNames(["en"], { type: "region" });
const countryName = (code: string) => COUNTRIES.of(code) ?? code;

const CODES = new Map<string, string>();
for (let a = 65; a <= 90; a++) {
  for (let b = 65; b <= 90; b++) {
    const code = String.fromCharCode(a, b);
    const name = countryName(code);
    if (name !== code) CODES.set(name.toLowerCase(), code);
  }
}

function barList(title: string, items: { label: string; hits: number }[], total: number): string {
  const rows = items
    .map(
      (i) =>
        `<li title="${escapeHtml(i.label)}" style="--share:${total ? (i.hits / total) * 100 : 0}%"><span>${escapeHtml(i.label)}</span><b class="num">${formatValue(i.hits, "count")}</b></li>`,
    )
    .join("");
  return `<section class="history-card"><header><h3>${escapeHtml(title)}</h3><span class="muted">Requests</span></header><ul class="history-bars">${rows}</ul></section>`;
}

function stamp(time: string): string {
  return formatAbs(Math.floor(Date.parse(time) / 1000));
}

const stops = new WeakMap<HTMLElement, () => void>();

function mount(root: HTMLElement) {
  stops.get(root)?.();
  root.dataset.bound = "1";
  const life = new AbortController();
  const traffic = root.dataset.history === "traffic";
  const find = <T extends HTMLElement>(name: string) => root.querySelector<T>(`[data-history-${name}]`);
  const host = find<HTMLSelectElement>("host")!;
  const source = find<HTMLSelectElement>("source");
  const name = find<HTMLSelectElement>("name")!;
  const text = find<HTMLInputElement>("text");
  const out = find("out")!;
  const error = find("error")!;
  const hosts = new Map([...host.options].map((o) => [o.value, o.textContent ?? ""]));

  let range: RangeExpr = { from: traffic ? "now-1h" : "now-24h", to: "now" };
  let refresh: Refresh = "live";
  let abort: AbortController | null = null;
  let loadedAt = 0;
  let typing = 0;
  let names = "";
  let busy = false;
  let stale = false;

  const picker = new TimePicker(range, refresh);
  root.querySelector(".metrics-bar")!.prepend(picker.el);

  const span = (): [number, number] => {
    const now = new Date();
    return [resolve(range.from, false, now) ?? seconds() - 3600, resolve(range.to, true, now) ?? seconds()];
  };

  const params = (from: number, to: number): Record<string, string> => {
    const typed = text!.value.trim();
    const country = traffic ? (CODES.get(typed.toLowerCase()) ?? "") : "";
    return {
      from: String(from),
      to: String(to),
      host: host.value,
      source: traffic ? "" : source!.value,
      name: name.value,
      country,
      q: country ? "" : typed,
    };
  };

  const fillNames = async (from: number, to: number, signal: AbortSignal) => {
    const query = params(from, to);
    if (traffic) query.traffic = "1";
    const found = await get<string[]>("/api/logs/names", query, signal);
    const chosen = name.value;
    if (chosen && !found.includes(chosen)) found.push(chosen);
    const key = found.join("\n");
    if (key === names) return;
    names = key;
    const first = name.options[0]!;
    name.replaceChildren(first, ...found.map((n) => new Option(n, n)));
    name.value = chosen;
  };

  let body: HTMLElement;
  let more: HTMLButtonElement;
  let status: HTMLElement;
  let pin: HTMLInputElement;
  let end: Follow;
  let oldest = "";
  const edge = new Set<string>();
  const identity = (r: Row) => [r._time, r.host, r.name, r._msg].join("\n");

  const mark = (rows: Row[]) => {
    const first = rows[0]?._time;
    if (!first) return;
    if (first !== oldest) edge.clear();
    oldest = first;
    for (const r of rows) if (r._time === first) edge.add(identity(r));
  };

  const line = (r: Row) => {
    const where = r.stack && r.service ? `${r.stack}/${r.service}` : r.name;
    const label = host.value ? where : `${hosts.get(r.host) ?? r.host} ${where}`;
    return logRow(stamp(r._time), label, stripAnsi(r._msg));
  };

  const buildSearch = () => {
    out.innerHTML = `
      <div class="logs">
        <div class="logs-bar">
          <button type="button" class="button" data-older hidden>Load older</button>
          <label class="check inline"><input type="checkbox" class="logs-follow" checked><span>Follow</span></label>
          <label class="check inline"><input type="checkbox" class="logs-time" checked><span>Time</span></label>
          <span class="logs-status muted"></span>
        </div>
        <div class="logs-body" tabindex="0"></div>
      </div>`;
    const box = out.firstElementChild as HTMLElement;
    body = box.querySelector(".logs-body")!;
    more = box.querySelector("[data-older]")!;
    status = box.querySelector(".logs-status")!;
    body.style.setProperty("--src-w", "20ch");
    pin = box.querySelector<HTMLInputElement>(".logs-follow")!;
    const time = box.querySelector<HTMLInputElement>(".logs-time")!;
    end = follow(body, (value) => (pin.checked = value));
    pin.addEventListener("change", () => end.set(pin.checked));
    time.addEventListener("change", () => body.classList.toggle("hide-time", !time.checked));
    more.addEventListener("click", () => void loadOlder());
  };

  let pressed = false;
  const release = () => (pressed = false);
  root.addEventListener("pointerdown", () => (pressed = true), { signal: life.signal });
  window.addEventListener("pointerup", release, { signal: life.signal });
  window.addEventListener("pointercancel", release, { signal: life.signal });

  const selecting = () => {
    const selection = getSelection();
    return pressed || (!!selection && !selection.isCollapsed && out.contains(selection.anchorNode));
  };

  const held = (auto: boolean) => {
    if (!auto || !selecting()) return false;
    stale = true;
    return true;
  };

  const loadSearch = async (from: number, to: number, signal: AbortSignal, auto: boolean) => {
    const reply = await get<{ full: boolean; lines: Row[] }>("/api/logs/search", { ...params(from, to), limit: String(PAGE) }, signal);
    if (held(auto)) return;
    body.replaceChildren(...reply.lines.map(line));
    oldest = "";
    edge.clear();
    mark(reply.lines);
    more.hidden = !reply.full;
    status.textContent = reply.lines.length ? `${reply.lines.length} lines` : "No matching logs";
  };

  const loadOlder = async () => {
    abort?.abort();
    const current = new AbortController();
    abort = current;
    busy = false;
    const [from, to] = span();
    end.set(false);
    more.disabled = true;
    try {
      const reply = await get<{ full: boolean; lines: Row[] }>("/api/logs/search", { ...params(from, to), until: oldest, limit: String(PAGE) }, current.signal);
      const fresh = reply.lines.filter((r) => !edge.has(identity(r)));
      end.prepend(fresh.map(line));
      mark(reply.lines);
      more.hidden = !reply.full || !fresh.length;
      status.textContent = `${body.childElementCount} lines`;
    } catch (e) {
      if (!current.signal.aborted) fail(e as Error);
    } finally {
      more.disabled = false;
    }
  };

  const charts: { chart: Chart; lines: (data: Traffic) => Line[] }[] = [];
  let tiles: HTMLElement;
  let tops: HTMLElement;
  let map: HTMLElement;
  let countries: HTMLElement;

  const points = (series: Series | undefined, data: Traffic, scale: number, zero: boolean): Point[] => {
    const found = new Map((series?.values ?? []).map(([t, v]) => [t, Number(v) * scale]));
    if (!zero) return [...found].map(([t, v]) => [t, v, v, v]);
    const list: Point[] = [];
    for (let t = Math.ceil(data.from / data.step) * data.step; t < data.to; t += data.step) {
      const v = found.get(t) ?? 0;
      list.push([t, v, v, v]);
    }
    return list;
  };

  const buildTraffic = () => {
    out.innerHTML = `<div class="history-stats"></div><div class="history-charts"></div><div class="history-geo"><div class="history-countries"></div><section class="history-card"><header><h3>Map</h3><a class="muted" href="https://db-ip.com" target="_blank" rel="noreferrer">IP Geolocation by DB-IP</a></header><div class="history-map"><div class="history-zoom"><button type="button" class="button" data-zoom-in aria-label="Zoom in">+</button><button type="button" class="button" data-zoom-out aria-label="Zoom out">−</button><button type="button" class="button" data-zoom-reset>Reset</button></div></div><p class="muted small"></p></section></div><div class="history-tops"></div>`;
    tiles = out.children[0] as HTMLElement;
    const grid = out.children[1] as HTMLElement;
    countries = out.querySelector<HTMLElement>(".history-countries")!;
    map = out.querySelector<HTMLElement>(".history-geo > section")!;
    tops = out.children[3] as HTMLElement;
    const add = (title: string, unit: Unit, lines: (data: Traffic) => Line[]) => {
      const chart = new Chart(grid, { title, unit });
      chart.onCursor = (t) => {
        for (const other of charts) if (other.chart !== chart) other.chart.setCursor(t);
      };
      chart.onZoom = (from, to) => set({ from: formatAbs(Math.floor(from)), to: formatAbs(Math.ceil(to)) });
      chart.onZoomOut = () => move(2, 0);
      charts.push({ chart, lines });
    };
    add("Requests per second", "number", (data) =>
      CLASSES.flatMap(([cls, color]) => {
        const series = data.classes.find((s) => s.metric.class === cls);
        return series ? [{ id: cls, label: cls, color, points: points(series, data, 1 / data.step, true) }] : [];
      }),
    );
    add("Response time (ms)", "number", (data) =>
      data.timing.map((s) => {
        const id = s.metric.__name__ ?? "";
        return { id, label: id, color: id === "p95" ? "#e3a857" : "#7aa7ff", points: points(s, data, 1000, false) };
      }),
    );
    add("Response traffic", "rate", (data) =>
      data.volume.length ? [{ id: "bytes", label: "Sent", color: "#6ccbd9", points: points(data.volume[0], data, 1 / data.step, true) }] : [],
    );
  };

  let world: ((hits: Map<string, number>) => Promise<void>) | null = null;

  const drawMap = async (items: { value: string; hits: string }[], total: number) => {
    const hits = new Map(items.map((i) => [i.value, Number(i.hits)]));
    world ??= worldMap(map.querySelector<HTMLElement>(".history-map")!, countryName, fail);
    await world(hits);
    const known = [...hits.values()].reduce((a, b) => a + b, 0);
    map.querySelector("p")!.textContent = total > known ? `${formatValue(total - known, "count")} requests from local or unknown addresses are not on the map` : "";
  };

  const loadTraffic = async (from: number, to: number, signal: AbortSignal, auto: boolean) => {
    const step = STEPS.find((s) => s >= (to - from) / 180) ?? 86400;
    const data = await get<Traffic>("/api/logs/traffic", { ...params(from, to), step: String(step) }, signal);
    if (held(auto)) return;
    const totals = data.totals ?? {};
    const count = (key: string) => Number(totals[key] ?? 0);
    const p95 = Number(totals.p95);
    const tile = (label: string, value: string, warn = false) => `<div class="stat-tile${warn ? " warn" : ""}"><span>${label}</span><b>${value}</b></div>`;
    tiles.innerHTML = [
      tile("Requests", formatValue(count("requests"), "count")),
      tile("Visitors (IPs)", formatValue(count("clients"), "count")),
      tile("4xx", formatValue(count("client_errors"), "count"), count("client_errors") > 0),
      tile("5xx", formatValue(count("server_errors"), "count"), count("server_errors") > 0),
      tile("Sent", formatValue(count("bytes"), "bytes")),
      tile("Response p95", totals.p95 && Number.isFinite(p95) ? p95 < 0.001 ? "&lt;1 ms" : `${(p95 * 1000).toFixed(0)} ms` : "–"),
    ].join("");
    for (const { chart, lines } of charts) {
      const list = lines(data);
      const has = list.some((l) => l.points.length);
      chart.empty(has ? null : "No data in this range");
      chart.setLines(list, { from: data.from, to: data.to, step: data.step });
    }
    const requests = count("requests");
    await drawMap(data.tops.find((t) => t.key === "country")?.items ?? [], requests);
    const list = (top: Traffic["tops"][number], limit: number) =>
      barList(
        top.title,
        top.items
          .map((i) => ({ label: top.key === "country" ? countryName(i.value) : i.value, hits: Number(i.hits) }))
          .sort((a, b) => b.hits - a.hits || a.label.localeCompare(b.label))
          .slice(0, limit),
        requests,
      );
    countries.innerHTML = list(data.tops.find((t) => t.key === "country")!, 12);
    tops.innerHTML = data.tops
      .filter((top) => top.key !== "country" && top.items.length)
      .map((top) => list(top, 10))
      .join("");
  };

  const fail = (e: Error) => {
    error.textContent = e.message;
    error.hidden = false;
  };

  const load = async (auto = false) => {
    abort?.abort();
    const current = new AbortController();
    abort = current;
    loadedAt = seconds();
    busy = true;
    stale = false;
    const [from, to] = span();
    try {
      await Promise.all([
        fillNames(from, to, current.signal),
        traffic ? loadTraffic(from, to, current.signal, auto) : loadSearch(from, to, current.signal, auto),
      ]);
      error.hidden = true;
    } catch (e) {
      if (!current.signal.aborted) fail(e as Error);
    } finally {
      if (abort === current) busy = false;
    }
  };

  const set = (next: RangeExpr) => {
    range = next;
    picker.setRange(next);
    void load();
  };

  const move = (factor: number, offset: number) => {
    const [from, to] = span();
    const length = to - from;
    const end = Math.min(to + length * offset + (length * (factor - 1)) / 2, seconds());
    set({ from: formatAbs(Math.floor(end - length * factor)), to: formatAbs(Math.ceil(end)) });
  };

  picker.onRange = set;
  picker.onShift = (dir) => move(1, dir / 2);
  picker.onZoomOut = () => move(2, 0);
  picker.onNow = () => void load();
  picker.onRefresh = (mode) => {
    refresh = mode;
    if (mode !== "off") void load();
  };
  root.addEventListener(
    "change",
    (event) => {
      if ((event.target as HTMLElement).tagName === "SELECT") void load();
    },
    { signal: life.signal },
  );
  text!.addEventListener(
    "input",
    () => {
      clearTimeout(typing);
      typing = window.setTimeout(() => void load(), 300);
    },
    { signal: life.signal },
  );

  if (traffic) buildTraffic();
  else buildSearch();
  void load();

  const following = () => !document.hidden && refresh !== "off" && isNow(range.to) && (traffic || pin.checked);

  const unlisten = window.onLive((message) => {
    if (message.t !== "hub" || message.kind !== "logs") return;
    if (host.value && message.agent !== host.value) return;
    if (traffic && !(message.data as { http?: boolean } | null)?.http) return;
    stale = true;
  });

  const stop = () => {
    life.abort();
    unlisten();
    clearInterval(timer);
    clearTimeout(typing);
    abort?.abort();
    picker.destroy();
  };
  stops.set(root, stop);

  const timer = window.setInterval(() => {
    if (!picker.el.isConnected) {
      stop();
      return;
    }
    if (!following() || busy || selecting()) return;
    const age = seconds() - loadedAt;
    if (refresh === "live" ? stale || age >= 30 : age >= Number(refresh)) void load(true);
  }, 500);
}

function scan() {
  for (const el of document.querySelectorAll<HTMLElement>("[data-history]:not([data-bound])")) mount(el);
}

new MutationObserver(scan).observe(document.body, { childList: true, subtree: true });
scan();

export {};
