import { Chart, formatValue } from "./useChart.js";
import type { ChartOptions, Line, Point } from "./useChart.js";
import { follow } from "./useFollow.js";
import type { Follow } from "./useFollow.js";
import { morph } from "./useLive.js";
import { SOURCE_WIDTH, logRow } from "./useLogs.js";
import { worldMap } from "./useMap.js";
import { apiError, escapeHtml, stripAnsi } from "./useStream.js";
import { TimePicker, formatAbs, isNow, resolve } from "./useTimeRange.js";
import type { RangeExpr, Refresh } from "./useTimeRange.js";

type Row = { _time: string; _msg: string; host: string; name: string; stack?: string; service?: string; source: string };
type Series = { metric: Record<string, string>; values: [number, string][] };
type Slice = { _time: string; class?: string; total: string };
type Top = { value: string; hits: string };
type Traffic = {
  from: number;
  to: number;
  step: number;
  classes: Slice[];
  timing: Series[];
  volume: Slice[];
  countries: Top[];
};
type Stored = { _time: string; host: string; name: string; _msg: string };

const PAGE = 500;
const TOP_PAGE = 100;
const STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 21600, 43200, 86400];
const CLASSES: [string, string][] = [["1xx", "#c58ae0"], ["2xx", "#46c27f"], ["3xx", "#7aa7ff"], ["4xx", "#e3a857"], ["5xx", "#f0706d"]];
const TIMINGS: [string, string][] = [["p50", "#7aa7ff"], ["p75", "#46c27f"], ["p95", "#e3a857"], ["p99", "#c58ae0"], ["max", "#f0706d"]];
const FILTERS: Record<string, string> = { country: "Country", client: "Visitor", path: "Path", vhost: "Domain", ua: "User agent" };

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
  const name = find<HTMLSelectElement>("name")!;
  const text = find<HTMLInputElement>("text");
  const out = find("out")!;
  const part = <T extends HTMLElement>(selector: string) => out.querySelector<T>(selector)!;
  const error = find("error")!;
  const hosts = new Map([...host.options].map((o) => [o.value, o.textContent ?? ""]));

  let range: RangeExpr = { from: "now-1h", to: "now" };
  let refresh: Refresh = "live";
  let abort: AbortController | null = null;
  let loadedAt = 0;
  let typing = 0;
  let names = "";
  let busy = false;
  let stale = false;
  let top = TOP_PAGE;

  const picker = traffic ? new TimePicker(range, refresh) : null;

  const picked = new Map<string, string>();
  const chips = document.createElement("div");
  chips.className = "history-picked";
  chips.hidden = true;
  if (picker) root.querySelector(".metrics-bar")!.replaceChildren(picker.el, chips);

  const span = (): [number, number] => {
    if (!traffic) return [0, seconds() + 60];
    const now = new Date();
    return [resolve(range.from, false, now) ?? seconds() - 3600, resolve(range.to, true, now) ?? seconds()];
  };

  const chosen = () => [...new Set([...name.selectedOptions].map((o) => o.value).filter(Boolean))];

  const params = (from: number, to: number): Record<string, string> => {
    const typed = text!.value.trim();
    const country = traffic ? (CODES.get(typed.toLowerCase()) ?? "") : "";
    return {
      from: String(from),
      to: String(to),
      host: host.value,
      source: traffic ? "" : "container",
      name: chosen().join(","),
      q: country ? "" : typed,
      ...Object.fromEntries(picked),
      country: picked.get("country") ?? country,
    };
  };

  const fillNames = (found: (string | [string, string])[]) => {
    const wanted = chosen();
    const rows = found.map((row): [string, string] => (typeof row === "string" ? ["", row] : row));
    for (const value of wanted) if (!rows.some((row) => row[1] === value)) rows.push(["", value]);
    const key = JSON.stringify(rows);
    if (key === names) return;
    names = key;
    const groups = new Map<string, HTMLOptionElement[]>();
    for (const [stack, value] of rows) groups.set(stack, [...(groups.get(stack) ?? []), new Option(value, value)]);
    const flat = groups.size === 1 && groups.has("");
    const nodes = [...groups].flatMap(([stack, options]): HTMLElement[] => {
      if (flat) return options;
      const group = document.createElement("optgroup");
      group.label = stack || "Other containers";
      group.append(...options);
      return [group];
    });
    name.replaceChildren(name.options[0]!, ...nodes);
    if (name.multiple) for (const o of name.options) o.selected = wanted.includes(o.value);
    else name.value = wanted[0] ?? "";
  };

  let body: HTMLElement;
  let more: HTMLButtonElement;
  let status: HTMLElement;
  let pin: HTMLInputElement;
  let end: Follow;
  let oldest = "";
  const edge = new Set<string>();
  const identity = (r: Stored) => [r._time, r.host, r.name, stripAnsi(r._msg)].join("\n");

  const mark = (rows: Stored[]) => {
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

  const fit = () => {
    const widest = Math.max(8, ...[...body.querySelectorAll(".source")].map((el) => el.textContent!.length));
    body.style.setProperty("--src-w", `${Math.min(SOURCE_WIDTH, widest)}ch`);
  };

  const hydrateSearch = () => {
    body = part(".logs-body");
    more = part("[data-older]");
    status = part(".logs-status");
    pin = part<HTMLInputElement>(".logs-follow");
    const time = part<HTMLInputElement>(".logs-time");
    end = follow(body, (value) => {
      const box = root.querySelector<HTMLInputElement>(".logs-follow");
      if (box) box.checked = value;
    });
    const rows = [...body.querySelectorAll<HTMLElement>("[data-t]")].map((el) => ({
      _time: el.dataset.t!,
      host: el.dataset.host!,
      name: el.dataset.name!,
      _msg: el.querySelector(".message")?.textContent ?? "",
      label: el.querySelector(".source")?.textContent ?? "",
    }));
    if (rows.length) body.replaceChildren(...rows.map((r) => logRow(stamp(r._time), r.label, r._msg)));
    fit();
    mark(rows);
    end.set(pin.checked);
    body.classList.toggle("hide-time", !time.checked);
    pin.addEventListener("change", () => end.set(pin.checked), { signal: life.signal });
    time.addEventListener("change", () => body.classList.toggle("hide-time", !time.checked), { signal: life.signal });
    more.addEventListener("click", () => void loadOlder(), { signal: life.signal });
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

  const loadNames = async (from: number, to: number, signal: AbortSignal) => {
    fillNames(await get<[string, string][]>("/api/logs/names", params(from, to), signal));
  };

  const loadSearch = async (from: number, to: number, signal: AbortSignal, auto: boolean) => {
    const reply = await get<{ full: boolean; lines: Row[] }>("/api/logs/search", { ...params(from, to), limit: String(PAGE) }, signal);
    if (held(auto)) return;
    body.replaceChildren(...reply.lines.map(line));
    fit();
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
      fit();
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
  let world: ((hits: Map<string, number>) => Promise<void>) | null = null;

  const points = (series: Series | undefined, scale: number): Point[] =>
    (series?.values ?? []).map(([t, v]) => [t, Number(v) * scale, Number(v) * scale, Number(v) * scale]);

  const slots = (list: Slice[], data: Traffic): Point[] => {
    const found = new Map(list.map((s) => [Date.parse(s._time) / 1000, Number(s.total)]));
    const out: Point[] = [];
    for (let t = Math.floor(data.from / data.step) * data.step; t < data.to; t += data.step) {
      const v = found.get(t) ?? 0;
      out.push([Math.max(t, data.from), v, v, v]);
    }
    return out;
  };

  const hydrateTraffic = () => {
    const grid = part(".history-charts");
    grid.replaceChildren();
    part(".history-map").querySelector(".history-world")?.remove();
    const zoom = part(".history-zoom");
    zoom.replaceWith(zoom.cloneNode(true));
    const add = (options: ChartOptions, lines: (data: Traffic) => Line[]) => {
      const chart = new Chart(grid, options);
      chart.onCursor = (t) => {
        for (const other of charts) if (other.chart !== chart) other.chart.setCursor(t);
      };
      chart.onZoom = (from, to) => set({ from: formatAbs(Math.floor(from)), to: formatAbs(Math.ceil(to)) });
      chart.onZoomOut = () => move(2, 0);
      charts.push({ chart, lines });
    };
    add({ title: "Requests", unit: "count", bars: true }, (data) =>
      CLASSES.flatMap(([cls, color]) => {
        const list = data.classes.filter((s) => s.class === cls);
        return list.length ? [{ id: cls, label: cls, color, points: slots(list, data) }] : [];
      }),
    );
    add({ title: "Response time (ms)", unit: "number", log: true, compact: true, over: "over" }, (data) =>
      TIMINGS.flatMap(([id, color]) => {
        const series = data.timing.find((s) => s.metric.__name__ === id);
        return series ? [{ id, label: id, color, points: points(series, 1000) }] : [];
      }),
    );
    add({ title: "Sent", unit: "bytes", bars: true }, (data) =>
      data.volume.length ? [{ id: "bytes", label: "Sent", color: "#6ccbd9", points: slots(data.volume, data) }] : [],
    );
  };

  const draw = async (source: HTMLElement) => {
    const json = source.querySelector<HTMLElement>("[data-history-data]")!.dataset.historyData;
    if (!json) return;
    const data = JSON.parse(json) as Traffic;
    for (const { chart, lines } of charts) {
      const list = lines(data);
      const has = list.some((l) => l.points.length);
      chart.empty(has ? null : "No data in this range");
      chart.setLines(list, { from: data.from, to: data.to, step: data.step });
    }
    world ??= worldMap(part(".history-map"), countryName, fail, (code) => toggle("country", code));
    await world(new Map(data.countries.map((i) => [i.value, Number(i.hits)])));
  };

  const loadTraffic = async (from: number, to: number, signal: AbortSignal, auto: boolean) => {
    const step = STEPS.find((s) => s >= (to - from) / 90) ?? 86400;
    const query = new URLSearchParams({ ...params(from, to), step: String(step), top: String(top) });
    const response = await fetch(`/traffic?${query}`, { signal, credentials: "same-origin" });
    if (!response.ok) throw new Error(await apiError(response));
    const page = new DOMParser().parseFromString(await response.text(), "text/html");
    const next = page.getElementById("history-traffic");
    if (!next) throw new Error("Traffic could not be loaded");
    const failed = next.querySelector("[data-history-error]:not([hidden])");
    if (failed) throw new Error(failed.textContent ?? "");
    if (held(auto)) return;
    for (const selector of [".history-stats", ".history-busy", ".history-countries", ".history-geo p", ".history-tops"]) {
      morph(part(selector), next.querySelector(selector)!);
    }
    fillNames([...next.querySelector<HTMLSelectElement>("[data-history-name]")!.options].slice(1).map((o) => o.value));
    await draw(next);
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
      await (traffic
        ? loadTraffic(from, to, current.signal, auto)
        : Promise.all([loadNames(from, to, current.signal), loadSearch(from, to, current.signal, auto)]));
      error.hidden = true;
    } catch (e) {
      if (!current.signal.aborted) fail(e as Error);
    } finally {
      if (abort === current) busy = false;
    }
  };

  const toggle = (key: string, value: string) => {
    if (picked.get(key) === value) picked.delete(key);
    else picked.set(key, value);
    chips.hidden = !picked.size;
    chips.innerHTML = [...picked]
      .map(([k, v]) => {
        const label = `${FILTERS[k]}: ${k === "country" ? countryName(v) : v}`;
        return `<button type="button" class="button" data-filter="${k}" data-value="${escapeHtml(v)}" title="${escapeHtml(label)}" aria-label="Remove filter ${escapeHtml(label)}"><span>${escapeHtml(label)}</span><b aria-hidden="true">×</b></button>`;
      })
      .join("");
    void load();
  };

  const choose = (event: Event) => {
    const el = (event.target as Element).closest<HTMLElement>("[data-filter]");
    const selection = getSelection();
    if (!el || (selection && !selection.isCollapsed && el.contains(selection.anchorNode))) return;
    toggle(el.dataset.filter!, el.dataset.value!);
  };
  root.addEventListener("click", choose, { signal: life.signal });
  root.addEventListener(
    "keydown",
    (event) => {
      if ((event.key !== "Enter" && event.key !== " ") || !(event.target as Element).matches("li[data-filter]")) return;
      event.preventDefault();
      choose(event);
    },
    { signal: life.signal },
  );

  root.addEventListener(
    "scroll",
    (event) => {
      const el = event.target as Element;
      if (!el.matches(".history-tops .history-bars") || el.childElementCount < top) return;
      if (el.scrollTop + el.clientHeight < el.scrollHeight - el.clientHeight) return;
      top = el.childElementCount + TOP_PAGE;
      void load();
    },
    { capture: true, signal: life.signal },
  );

  const set = (next: RangeExpr) => {
    range = next;
    picker?.setRange(next);
    void load();
  };

  const move = (factor: number, offset: number) => {
    const [from, to] = span();
    const length = to - from;
    const end = Math.min(to + length * offset + (length * (factor - 1)) / 2, seconds());
    set({ from: formatAbs(Math.floor(end - length * factor)), to: formatAbs(Math.ceil(end)) });
  };

  if (picker) {
    picker.onRange = set;
    picker.onShift = (dir) => move(1, dir / 2);
    picker.onZoomOut = () => move(2, 0);
    picker.onNow = () => void load();
    picker.onRefresh = (mode) => {
      refresh = mode;
      if (mode !== "off") void load();
    };
  }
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

  loadedAt = seconds();
  if (traffic) {
    hydrateTraffic();
    void draw(root).catch((e) => fail(e as Error));
  } else {
    hydrateSearch();
  }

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
    picker?.destroy();
  };
  stops.set(root, stop);

  const timer = window.setInterval(() => {
    if (!root.isConnected) {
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
