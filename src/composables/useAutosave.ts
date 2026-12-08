const PREFIX = "senn:draft:";
const savers = new Set<Autosave>();

function keys(prefix: string): string[] {
  const exact = PREFIX + prefix;
  return Object.keys(localStorage).filter((k) => k === exact || k.startsWith(exact.endsWith("/") ? exact : `${exact}/`));
}

export const drafts = {
  read<T>(key: string): T | null {
    try {
      return JSON.parse(localStorage.getItem(PREFIX + key) ?? "null") as T | null;
    } catch {
      return null;
    }
  },
  write(key: string, value: unknown) {
    try {
      localStorage.setItem(PREFIX + key, JSON.stringify(value));
    } catch {
      return;
    }
  },
  drop(key: string) {
    try {
      localStorage.removeItem(PREFIX + key);
    } catch {
      return;
    }
  },
  under(prefix: string): string[] {
    try {
      return keys(prefix).map((k) => k.slice(PREFIX.length));
    } catch {
      return [];
    }
  },
  move(from: string, to: string) {
    for (const key of this.under(from)) {
      this.write(to + key.slice(from.length), this.read(key));
      this.drop(key);
    }
  },
};

export class Autosave {
  private timer = 0;
  private pending = false;
  private chain: Promise<unknown> = Promise.resolve();

  constructor(
    private save: () => Promise<unknown>,
    private delay = 2000,
  ) {
    savers.add(this);
  }

  touch() {
    this.pending = true;
    clearTimeout(this.timer);
    this.timer = window.setTimeout(() => void this.flush(), this.delay);
  }

  flush(): Promise<unknown> {
    clearTimeout(this.timer);
    if (this.pending) {
      this.pending = false;
      this.chain = this.chain.then(() => this.save());
    }
    return this.chain;
  }

  now(): Promise<unknown> {
    this.pending = true;
    return this.flush();
  }

  cancel() {
    clearTimeout(this.timer);
    this.pending = false;
  }
}

export function keepalive(body: string): boolean {
  return new Blob([body]).size < 60000;
}

function flushAll() {
  for (const saver of savers) void saver.flush();
}

window.addEventListener("pagehide", flushAll);
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "hidden") flushAll();
});
document.addEventListener(
  "click",
  (event) => {
    if (!(event.target as HTMLElement).closest('[data-api="/api/auth/logout"]')) return;
    for (const saver of savers) saver.cancel();
    for (const key of Object.keys(localStorage)) if (key.startsWith(PREFIX)) localStorage.removeItem(key);
  },
  true,
);
