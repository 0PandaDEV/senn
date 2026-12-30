import { icon } from "./useIcons.js";
import { escapeHtml } from "./useStream.js";

const IOS = CSS.supports("-webkit-touch-callout", "none");

const VALUE = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!;
const INDEX = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "selectedIndex")!;

let closeOpen: (() => void) | null = null;

function enhance(select: HTMLSelectElement) {
  if (select.dataset.enhanced) return;
  select.dataset.enhanced = "1";
  if (select.hasAttribute("data-multiple")) select.multiple = true;
  const wrap = document.createElement("div");
  wrap.className = `select ${select.dataset.select ?? ""}`.trim();
  select.parentNode!.insertBefore(wrap, select);
  wrap.appendChild(select);
  const button = document.createElement("button");
  button.type = "button";
  button.className = "select-button";
  button.setAttribute("aria-haspopup", "listbox");
  button.setAttribute("aria-expanded", "false");
  if (select.getAttribute("aria-label")) button.setAttribute("aria-label", select.getAttribute("aria-label")!);
  button.innerHTML = `<span class="select-label"></span>${icon("chevron", 14)}`;
  wrap.appendChild(button);
  const labelEl = button.querySelector<HTMLElement>(".select-label")!;
  if (select.hasAttribute("data-mid-label")) labelEl.dataset.mid = "";

  const picked = () => new Set([...select.selectedOptions].map((o) => o.value).filter(Boolean));

  const label = () => {
    const many = picked();
    const one = select.multiple ? ([...select.selectedOptions].find((o) => o.value) ?? select.options[0]) : select.selectedOptions[0];
    labelEl.textContent = select.multiple && many.size > 1 ? `${many.size} selected` : (one?.textContent ?? "");
    button.disabled = select.disabled || select.options.length === 0;
  };
  Object.defineProperty(select, "value", {
    configurable: true,
    get() {
      return VALUE.get!.call(this);
    },
    set(v: string) {
      VALUE.set!.call(this, v);
      label();
    },
  });
  Object.defineProperty(select, "selectedIndex", {
    configurable: true,
    get() {
      return INDEX.get!.call(this);
    },
    set(v: number) {
      INDEX.set!.call(this, v);
      label();
    },
  });
  new MutationObserver(label).observe(select, { childList: true, subtree: true, attributes: true });
  select.addEventListener("change", label);
  label();

  let menu: HTMLElement | null = null;
  let active = -1;

  const items = () => (menu ? [...menu.querySelectorAll<HTMLElement>(".select-option:not([hidden])")] : []);

  const highlight = (i: number) => {
    const list = items();
    if (!list.length) return;
    active = (i + list.length) % list.length;
    list.forEach((el, n) => el.classList.toggle("active", n === active));
    list[active]!.scrollIntoView({ block: "nearest" });
  };

  const close = () => {
    window.removeEventListener("scroll", onScroll, true);
    window.removeEventListener("resize", onResize);
    menu?.remove();
    menu = null;
    wrap.classList.remove("open");
    button.setAttribute("aria-expanded", "false");
    if (closeOpen === close) closeOpen = null;
  };

  const isOn = (value: string, on: boolean) => {
    if (!select.multiple) return on;
    return value ? picked().has(value) : !picked().size;
  };

  const toggle = (values: string[]) => {
    const on = !values.every((v) => picked().has(v));
    const all = values.length === 1 && !values[0];
    for (const o of select.options) {
      if (all || !o.value) o.selected = false;
      else if (values.includes(o.value)) o.selected = on;
    }
    label();
    for (const el of menu?.querySelectorAll<HTMLElement>(".select-option") ?? []) el.setAttribute("aria-selected", String(isOn(el.dataset.value!, false)));
    select.dispatchEvent(new Event("change", { bubbles: true }));
  };

  const choose = (value: string) => {
    if (select.multiple) return toggle([value]);
    close();
    button.focus();
    if (value === VALUE.get!.call(select)) return;
    VALUE.set!.call(select, value);
    label();
    select.dispatchEvent(new Event("change", { bubbles: true }));
  };

  const option = (o: HTMLOptionElement) =>
    `<div class="select-option" role="option" data-value="${escapeHtml(o.value)}" aria-selected="${isOn(o.value, o.selected)}">${escapeHtml(o.textContent ?? "")}</div>`;

  const place = () => {
    if (!menu) return;
    const rect = button.getBoundingClientRect();
    const gap = 4;
    menu.style.minWidth = `${rect.width}px`;
    const height = menu.offsetHeight;
    const below = window.innerHeight - rect.bottom - gap;
    const top = below >= height || below >= rect.top - gap ? rect.bottom + gap : rect.top - gap - height;
    menu.style.top = `${Math.max(gap, top)}px`;
    if (wrap.classList.contains("right")) {
      menu.style.left = "auto";
      menu.style.right = `${Math.max(gap, window.innerWidth - rect.right)}px`;
    } else {
      const width = menu.offsetWidth;
      menu.style.left = `${Math.max(gap, Math.min(rect.left, window.innerWidth - width - gap))}px`;
    }
  };

  const onScroll = (event: Event) => {
    const target = event.target;
    if (!(target === document || (target instanceof Node && target.contains(wrap)))) return;
    if (menu?.contains(document.activeElement)) place();
    else close();
  };

  let viewport = 0;
  const onResize = () => {
    if (window.innerWidth === viewport) place();
    else close();
  };

  const filter = (query: string) => {
    if (!menu) return;
    const wanted = query.trim().toLowerCase();
    let group: HTMLElement | null = null;
    for (const el of menu.querySelector<HTMLElement>(".select-list")!.children as HTMLCollectionOf<HTMLElement>) {
      if (el.classList.contains("select-group")) {
        group = el;
        el.hidden = true;
        continue;
      }
      el.hidden = !el.textContent!.toLowerCase().includes(wanted);
      if (!el.hidden && group) group.hidden = false;
    }
    menu.querySelector<HTMLElement>(".select-none")!.hidden = items().length > 0;
    active = -1;
    highlight(0);
    place();
  };

  const onKey = (event: KeyboardEvent) => {
    const typing = event.target instanceof HTMLInputElement;
    if (!menu) {
      if (["ArrowDown", "ArrowUp", "Enter", " "].includes(event.key)) {
        event.preventDefault();
        open();
      }
      return;
    }
    if (typing && [" ", "Home", "End"].includes(event.key)) return;
    if (event.key === "ArrowDown") highlight(active + 1);
    else if (event.key === "ArrowUp") highlight(active - 1);
    else if (event.key === "Home") highlight(0);
    else if (event.key === "End") highlight(-1);
    else if (event.key === "Enter" || event.key === " ") {
      const el = items()[active];
      if (el) choose(el.dataset.value!);
    } else if (event.key === "Escape" || event.key === "Tab") {
      event.stopPropagation();
      close();
      button.focus();
      if (event.key === "Tab") return;
    } else return;
    event.preventDefault();
  };

  const onBlur = () => setTimeout(() => menu && !wrap.contains(document.activeElement) && close(), 0);

  const open = () => {
    closeOpen?.();
    let html = "";
    for (const child of select.children) {
      if (child instanceof HTMLOptGroupElement) {
        html += `<div class="select-group">${escapeHtml(child.label)}</div>`;
        for (const o of child.querySelectorAll("option")) html += option(o);
      } else if (child instanceof HTMLOptionElement) {
        html += option(child);
      }
    }
    menu = document.createElement("div");
    menu.className = "select-menu";
    menu.setAttribute("role", "listbox");
    if (select.multiple) menu.setAttribute("aria-multiselectable", "true");
    if (!IOS) menu.setAttribute("popover", "manual");
    menu.innerHTML = `<input type="search" class="select-search" size="1" placeholder="Search" aria-label="Search options" autocomplete="off" spellcheck="false"><div class="select-list">${html}</div><p class="select-none muted" hidden>No matches</p>`;
    wrap.appendChild(menu);
    if (!IOS) menu.showPopover();
    place();
    menu.style.width = `${menu.offsetWidth}px`;
    viewport = window.innerWidth;
    const search = menu.querySelector<HTMLInputElement>(".select-search")!;
    search.addEventListener("input", () => filter(search.value));
    search.addEventListener("keydown", onKey);
    search.addEventListener("blur", onBlur);
    search.focus({ preventScroll: true });
    wrap.classList.add("open");
    button.setAttribute("aria-expanded", "true");
    closeOpen = close;
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onResize);
    const list = items();
    highlight(Math.max(0, list.findIndex((el) => el.getAttribute("aria-selected") === "true")));
    menu.addEventListener("mousedown", (event) => {
      if (event.target !== search) event.preventDefault();
    });
    menu.addEventListener("click", (event) => {
      const el = (event.target as HTMLElement).closest<HTMLElement>(".select-option");
      if (el) return choose(el.dataset.value!);
      const group = (event.target as HTMLElement).closest<HTMLElement>(".select-group");
      if (!group || !select.multiple) return;
      const values: string[] = [];
      for (let next = group.nextElementSibling as HTMLElement | null; next?.matches(".select-option"); next = next.nextElementSibling as HTMLElement | null) values.push(next.dataset.value!);
      toggle(values);
    });
    menu.addEventListener("mousemove", (event) => {
      const el = (event.target as HTMLElement).closest<HTMLElement>(".select-option");
      if (el) highlight(items().indexOf(el));
    });
  };

  button.addEventListener("click", () => (menu ? close() : open()));
  button.addEventListener("blur", onBlur);
  button.addEventListener("keydown", onKey);
}

document.addEventListener("mousedown", (event) => {
  if (closeOpen && !(event.target as HTMLElement).closest(".select.open")) closeOpen();
});

function scan() {
  for (const select of document.querySelectorAll<HTMLSelectElement>("select[data-select]:not([data-enhanced])")) enhance(select);
}

new MutationObserver(scan).observe(document.body, { childList: true, subtree: true });
scan();

export {};
