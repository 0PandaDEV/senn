export type Follow = { snap: () => void; set: (value: boolean) => void };

const SLACK = 2;
const followed = new WeakMap<HTMLElement, Follow>();

export function follow(el: HTMLElement, changed?: (value: boolean) => void): Follow {
  const existing = followed.get(el);
  if (existing) return existing;
  let pinned = true;
  let last = 0;
  const atEnd = () => el.scrollHeight - el.clientHeight - el.scrollTop <= SLACK;
  const pin = (value: boolean) => {
    if (value === pinned) return;
    pinned = value;
    changed?.(value);
  };
  const track = () => {
    if (atEnd()) pin(true);
    else if (el.scrollTop < last - SLACK) pin(false);
    last = el.scrollTop;
  };
  const snap = () => {
    if (!el.clientHeight) {
      last = 0;
      return;
    }
    if (el.scrollTop < last - SLACK) track();
    if (!pinned) return;
    el.scrollTop = el.scrollHeight;
    last = el.scrollTop;
  };
  el.style.overflowAnchor = "none";
  el.addEventListener("scroll", () => {
    if (el.clientHeight) track();
  });
  new ResizeObserver(snap).observe(el);
  new MutationObserver(snap).observe(el, { childList: true, subtree: true, characterData: true });
  const made: Follow = {
    snap,
    set(value) {
      pin(value);
      last = 0;
      snap();
    },
  };
  followed.set(el, made);
  return made;
}
