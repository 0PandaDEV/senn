const SELECTOR = ".sidebar-main, .log-list, .logs-body, .jobs-body, .files-entries, .files-error, .tp-list, .history-bars, .select-list, .complete-list, .dialog-body, .editor-input, .tabs, .tabbar, .jobs-tabs, .chart-stats";
const rem = () => parseFloat(getComputedStyle(document.documentElement).fontSize);
const LINGER = 900;

const rails = new WeakMap<HTMLElement, HTMLElement>();
const owners = new WeakMap<Node, HTMLElement>();
const hovered = new WeakSet<Element>();
const timers = new WeakMap<HTMLElement, number>();
const dirty = new Set<HTMLElement>();
let queued = false;
let count = 0;

const thumb = (bar: HTMLElement) => bar.firstElementChild as HTMLElement;

function extent(el: HTMLElement) {
  const style = getComputedStyle(el);
  const start = parseFloat(style.paddingTop);
  const end = parseFloat(style.paddingBottom);
  const size = el.scrollHeight;
  const view = el.clientHeight;
  const track = view - start - end;
  const length = Math.max(2 * rem(), (track * view) / size);
  const offset = size > view ? ((track - length) * el.scrollTop) / (size - view) : 0;
  return { style, start, end, size, view, track, length, offset };
}

function move(el: HTMLElement, bar: HTMLElement) {
  const { length, offset } = extent(el);
  const grip = thumb(bar);
  grip.style.height = `${length}px`;
  grip.style.transform = `translateY(${offset}px)`;
}

function place(el: HTMLElement, bar: HTMLElement) {
  const { style, start, end, size, view } = extent(el);
  const scrolls = el.offsetHeight > 0 && size - view > 1 && style.overflowY !== "visible";
  if (bar.hidden === scrolls) bar.hidden = !scrolls;
  if (!scrolls) return;
  bar.style.top = `calc(anchor(top) + ${start}px)`;
  bar.style.bottom = `calc(anchor(bottom) + ${end}px)`;
  move(el, bar);
}

function show(el: HTMLElement) {
  const bar = rails.get(el);
  bar?.toggleAttribute("data-on", hovered.has(el) || hovered.has(thumb(bar)) || timers.has(el));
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
  const bar = rails.get(el);
  if (!bar) return;
  if (!el.hasAttribute("data-fade")) {
    el.setAttribute("data-fade", "");
    el.style.setProperty("anchor-name", bar.style.getPropertyValue("position-anchor"));
  }
  if (bar.parentElement !== el.parentElement) el.after(bar);
  place(el, bar);
}

const remove = (el: HTMLElement) => rails.get(el)?.remove();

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

function rail(el: HTMLElement, name: string) {
  const bar = document.createElement("scroll-rail");
  bar.className = "scroll-rail";
  bar.dataset.client = "";
  bar.setAttribute("aria-hidden", "true");
  const grip = document.createElement("i");
  bar.append(grip);
  bar.style.setProperty("position-anchor", name);
  owners.set(bar, el);
  watch(el, grip);
  grip.addEventListener("pointerdown", (event) => {
    event.preventDefault();
    grip.setPointerCapture(event.pointerId);
    const from = event.clientY;
    const scrolled = el.scrollTop;
    const { size, view, track, length } = extent(el);
    const ratio = (size - view) / Math.max(1, track - length);
    const drag = (next: PointerEvent) => {
      el.scrollTop = scrolled + (next.clientY - from) * ratio;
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
  return bar;
}

function track(el: HTMLElement) {
  if (rails.has(el)) return mark(el);
  const name = `--scroll-${++count}`;
  el.style.setProperty("anchor-name", name);
  el.setAttribute("data-fade", "");
  rails.set(el, rail(el, name));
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
    const bar = rails.get(el);
    if (!bar) return;
    if (!bar.hidden) move(el, bar);
    linger(el);
  },
  true,
);

scan(document.body);

export {};
