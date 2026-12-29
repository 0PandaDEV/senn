const SELECTOR = ".sidebar-main, .log-list, .logs-body, .jobs-body, .files-entries, .files-error, .tp-list, .history-bars, .select-list, .complete-list, .dialog-body, .editor-input, .tabs, .tabbar, .jobs-tabs, .chart-stats";
const rem = () => parseFloat(getComputedStyle(document.documentElement).fontSize);
const LINGER = 900;

type Rail = { bar: HTMLElement; axis: "x" | "y" };

const rails = new WeakMap<HTMLElement, Rail[]>();
const owners = new WeakMap<Node, HTMLElement>();
const hovered = new WeakSet<Element>();
const timers = new WeakMap<HTMLElement, number>();
const dirty = new Set<HTMLElement>();
let queued = false;
let count = 0;

const position = (el: HTMLElement, axis: Rail["axis"]) => (axis === "y" ? el.scrollTop : el.scrollLeft);

const thumb = (rail: Rail) => rail.bar.firstElementChild as HTMLElement;

function extent(el: HTMLElement, rail: Rail) {
  const vertical = rail.axis === "y";
  const style = getComputedStyle(el);
  const start = parseFloat(vertical ? style.paddingTop : style.paddingLeft);
  const end = parseFloat(vertical ? style.paddingBottom : style.paddingRight);
  const size = vertical ? el.scrollHeight : el.scrollWidth;
  const view = vertical ? el.clientHeight : el.clientWidth;
  const track = view - start - end;
  const length = Math.max(2 * rem(), (track * view) / size);
  const offset = size > view ? ((track - length) * position(el, rail.axis)) / (size - view) : 0;
  return { vertical, style, start, end, size, view, track, length, offset };
}

function move(el: HTMLElement, rail: Rail) {
  const { vertical, length, offset } = extent(el, rail);
  const grip = thumb(rail);
  grip.style[vertical ? "height" : "width"] = `${length}px`;
  grip.style.transform = vertical ? `translateY(${offset}px)` : `translateX(${offset}px)`;
}

function place(el: HTMLElement, rail: Rail) {
  const { bar, axis } = rail;
  const { vertical, style, start, end, size, view } = extent(el, rail);
  const clipped = axis === "y" ? style.overflowY : style.overflowX;
  const scrolls = el.offsetHeight > 0 && size - view > 1 && clipped !== "visible";
  if (bar.hidden === scrolls) bar.hidden = !scrolls;
  if (!scrolls) return;
  bar.style[vertical ? "top" : "left"] = `calc(anchor(${vertical ? "top" : "left"}) + ${start}px)`;
  bar.style[vertical ? "bottom" : "right"] = `calc(anchor(${vertical ? "bottom" : "right"}) + ${end}px)`;
  move(el, rail);
}

function show(el: HTMLElement) {
  for (const rail of rails.get(el) ?? []) rail.bar.toggleAttribute("data-on", hovered.has(el) || hovered.has(thumb(rail)) || timers.has(el));
}

function linger(el: HTMLElement) {
  clearTimeout(timers.get(el));
  timers.set(
    el,
    window.setTimeout(() => {
      timers.delete(el);
      show(el);
    }, LINGER),
  );
  show(el);
}

function watch(el: HTMLElement, target: HTMLElement) {
  target.addEventListener("pointerenter", () => {
    hovered.add(target);
    show(el);
  });
  target.addEventListener("pointerleave", () => {
    hovered.delete(target);
    linger(el);
  });
}

function measure(el: HTMLElement) {
  const found = rails.get(el);
  if (!found) return;
  if (!el.hasAttribute("data-fade")) {
    el.setAttribute("data-fade", "");
    el.style.setProperty("anchor-name", found[0].bar.style.getPropertyValue("position-anchor"));
  }
  for (const rail of found) {
    if (rail.bar.parentElement !== el.parentElement) el.after(rail.bar);
    place(el, rail);
  }
}

const remove = (el: HTMLElement) => rails.get(el)?.forEach((r) => r.bar.remove());

function flush() {
  queued = false;
  for (const el of dirty) {
    if (el.isConnected) measure(el);
    else remove(el);
  }
  dirty.clear();
}

function mark(el: HTMLElement) {
  dirty.add(el);
  if (queued) return;
  queued = true;
  requestAnimationFrame(flush);
}

const sizer = new ResizeObserver((entries) => {
  for (const entry of entries) mark(entry.target as HTMLElement);
});

function rail(el: HTMLElement, axis: Rail["axis"], name: string): Rail {
  const bar = document.createElement("scroll-rail");
  bar.className = "scroll-rail";
  bar.dataset.axis = axis;
  bar.dataset.client = "";
  bar.setAttribute("aria-hidden", "true");
  const grip = document.createElement("i");
  bar.append(grip);
  bar.style.setProperty("position-anchor", name);
  const made: Rail = { bar, axis };
  owners.set(bar, el);
  watch(el, grip);
  grip.addEventListener("pointerdown", (event) => {
    event.preventDefault();
    grip.setPointerCapture(event.pointerId);
    const vertical = axis === "y";
    const from = vertical ? event.clientY : event.clientX;
    const scrolled = position(el, axis);
    const { size, view, track, length } = extent(el, made);
    const ratio = (size - view) / Math.max(1, track - length);
    const drag = (next: PointerEvent) => {
      const value = scrolled + ((vertical ? next.clientY : next.clientX) - from) * ratio;
      if (vertical) el.scrollTop = value;
      else el.scrollLeft = value;
    };
    const stop = () => {
      grip.removeEventListener("pointermove", drag);
      grip.removeEventListener("lostpointercapture", stop);
    };
    grip.addEventListener("pointermove", drag);
    grip.addEventListener("lostpointercapture", stop);
  });
  grip.addEventListener(
    "wheel",
    (event) => {
      event.preventDefault();
      el.scrollBy(event.deltaX, event.deltaY);
    },
    { passive: false },
  );
  return made;
}

function track(el: HTMLElement) {
  if (rails.has(el)) return mark(el);
  const name = `--scroll-${++count}`;
  el.style.setProperty("anchor-name", name);
  el.setAttribute("data-fade", "");
  rails.set(el, [rail(el, "y", name), rail(el, "x", name)]);
  el.addEventListener("input", () => mark(el));
  watch(el, el);
  sizer.observe(el);
  mark(el);
}

function scan(node: Node) {
  if (!(node instanceof HTMLElement)) return;
  if (node.matches(SELECTOR)) track(node);
  for (const el of node.querySelectorAll<HTMLElement>(SELECTOR)) track(el);
}

function drop(node: Node) {
  if (!(node instanceof HTMLElement) || node.isConnected) return;
  for (const el of [node, ...node.querySelectorAll<HTMLElement>(SELECTOR)]) remove(el);
}

new MutationObserver((mutations) => {
  for (const m of mutations) {
    for (const node of m.addedNodes) scan(node);
    for (const node of m.removedNodes) {
      drop(node);
      const owner = owners.get(node);
      if (owner?.isConnected && !node.isConnected) mark(owner);
    }
    const target = m.target instanceof Element ? m.target : m.target.parentElement;
    const owner = target?.closest<HTMLElement>(`${SELECTOR}, .editor-view`);
    const el = owner?.matches(".editor-view") ? owner.querySelector<HTMLElement>(".editor-input") : owner;
    if (el && rails.has(el)) mark(el);
  }
}).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ["class", "hidden", "data-fade"] });

document.addEventListener(
  "scroll",
  (event) => {
    const el = event.target;
    if (!(el instanceof HTMLElement)) return;
    const found = rails.get(el);
    if (!found) return;
    for (const r of found) if (!r.bar.hidden) move(el, r);
    linger(el);
  },
  true,
);

scan(document.body);

export {};
