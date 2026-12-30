const SECTIONS = ["stacks", "containers", "images", "volumes", "networks", "files"];

function remember(id: string) {
  document.cookie = `senn_host=${encodeURIComponent(id)}; path=/; max-age=31536000; samesite=lax`;
}

function current(): { id: string; section: string } | null {
  const m = location.pathname.match(/^\/hosts\/([^/]+)(?:\/([^/]+))?/);
  if (!m) return null;
  return { id: decodeURIComponent(m[1]!), section: SECTIONS.includes(m[2] ?? "") ? m[2]! : "" };
}

function sync() {
  const here = current();
  if (here) remember(here.id);
}

function visit(href: string) {
  const link = document.createElement("a");
  link.href = href;
  link.dataset.topcoatLink = "never";
  document.body.append(link);
  link.click();
  link.remove();
}

document.addEventListener("change", (event) => {
  const select = (event.target as HTMLElement).closest<HTMLSelectElement>("[data-host-select]");
  if (select) {
    const here = current();
    remember(select.value);
    visit(`/hosts/${encodeURIComponent(select.value)}${here?.section ? `/${here.section}` : ""}`);
  }
});

let last = "";
function watch() {
  if (location.pathname === last) return;
  last = location.pathname;
  sync();
}

new MutationObserver(watch).observe(document.body, { childList: true, subtree: true });
window.addEventListener("popstate", watch);
watch();

export {};
