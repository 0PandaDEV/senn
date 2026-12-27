type Id = { source: string; id: string };
type Camera = { zoom: number };
type Bounds = { getWest(): number; getEast(): number; getSouth(): number; getNorth(): number };
type MapEvent = { point: { x: number; y: number } };
type GL = {
  on(type: string, run: (event: MapEvent) => void): void;
  once(type: string, run: () => void): void;
  getZoom(): number;
  getBounds(): Bounds;
  getCanvas(): HTMLCanvasElement;
  queryRenderedFeatures(point: MapEvent["point"], options: { layers: string[] }): { properties: { c: string } }[];
  cameraForBounds(bounds: number[][]): Camera | undefined;
  setMinZoom(zoom: number): void;
  fitBounds(bounds: number[][], options?: { duration: number }): void;
  setFeatureState(feature: Id, state: Record<string, number | boolean>): void;
  removeFeatureState(feature: { source: string }): void;
  zoomIn(): void;
  zoomOut(): void;
  resize(): void;
  remove(): void;
  touchZoomRotate: { disableRotation(): void };
};
type Library = { Map: new (options: Record<string, unknown>) => GL };

const LIBRARY = "/vendor/maplibre";
const WORLD = [
  [-180, -56],
  [180, 83],
];
const DEEPEST = 8;
const SOURCE = "world";

let library: Promise<Library> | null = null;

function load(): Promise<Library> {
  if (!library) {
    const path = `${LIBRARY}/maplibre-gl.mjs`;
    library = import(path) as Promise<Library>;
    library.catch(() => (library = null));
  }
  return library;
}

function styled(box: HTMLElement): Promise<void> {
  return new Promise((resolve, reject) => {
    const css = document.createElement("link");
    css.rel = "stylesheet";
    css.href = `${LIBRARY}/maplibre-gl.css`;
    css.onload = () => resolve();
    css.onerror = () => reject(new Error("Could not load the map"));
    box.append(css);
  });
}

function solid(value: string): string {
  const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
  ctx.fillStyle = value;
  ctx.fillRect(0, 0, 1, 1);
  const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
  return `rgb(${r}, ${g}, ${b})`;
}

export function worldMap(box: HTMLElement, name: (code: string) => string, fail: (e: Error) => void) {
  const view = document.createElement("div");
  view.className = "history-world";
  view.setAttribute("role", "img");
  view.setAttribute("aria-label", "Requests by country");
  view.setAttribute("data-fade-on", "");
  box.append(view);

  let hits = new Map<string, number>();
  let paint = () => {};
  let started = false;

  const start = async () => {
    const [{ Map: Gl }] = await Promise.all([load(), styled(box)]);
    if (!view.isConnected) return;
    const style = getComputedStyle(box);
    const color = (key: string) => solid(style.getPropertyValue(key).trim());
    const land = color("--element-hover");
    const lit = color("--accent");
    const line = color("--text");
    const hovered = ["boolean", ["feature-state", "hover"], false];
    const polygons = ["==", ["geometry-type"], "Polygon"];
    const dots = ["==", ["geometry-type"], "Point"];
    const map = new Gl({
      container: view,
      attributionControl: false,
      renderWorldCopies: false,
      dragRotate: false,
      pitchWithRotate: false,
      touchPitch: false,
      cooperativeGestures: matchMedia("(pointer: coarse)").matches,
      maxZoom: DEEPEST,
      minZoom: -2,
      maxBounds: WORLD,
      bounds: WORLD,
      style: {
        version: 8,
        sources: { [SOURCE]: { type: "geojson", data: `${location.origin}/world.geojson`, promoteId: "c" } },
        layers: [
          { id: "land", type: "fill", source: SOURCE, filter: polygons, paint: { "fill-color": land } },
          { id: "lit", type: "fill", source: SOURCE, filter: polygons, paint: { "fill-color": lit, "fill-opacity": ["number", ["feature-state", "share"], 0] } },
          {
            id: "line",
            type: "line",
            source: SOURCE,
            filter: polygons,
            paint: { "line-color": line, "line-opacity": ["case", hovered, 1, 0.22], "line-width": ["case", hovered, 1.25, 0.5] },
          },
          {
            id: "dot",
            type: "circle",
            source: SOURCE,
            filter: dots,
            paint: {
              "circle-radius": 3.5,
              "circle-color": lit,
              "circle-opacity": ["number", ["feature-state", "share"], 0],
              "circle-stroke-color": line,
              "circle-stroke-width": 1,
              "circle-stroke-opacity": ["case", hovered, 1, [">", ["number", ["feature-state", "share"], 0], 0], 0.3, 0],
            },
          },
        ],
      },
    });
    map.touchZoomRotate.disableRotation();

    const fade = () => {
      const seen = map.getBounds();
      view.toggleAttribute("data-fade-l", seen.getWest() > -179);
      view.toggleAttribute("data-fade-r", seen.getEast() < 179);
      view.toggleAttribute("data-fade-t", seen.getNorth() < 82);
      view.toggleAttribute("data-fade-b", seen.getSouth() > -55);
    };

    let hover = "";
    const point = (code: string) => {
      if (code === hover) return;
      if (hover) map.setFeatureState({ source: SOURCE, id: hover }, { hover: false });
      hover = code;
      if (code) map.setFeatureState({ source: SOURCE, id: code }, { hover: true });
    };
    const over = (event: MapEvent) => {
      const code = map.queryRenderedFeatures(event.point, { layers: ["dot", "land"] })[0]?.properties.c ?? "";
      point(code);
      map.getCanvas().title = code ? `${name(code)}: ${hits.get(code) ?? 0}` : "";
    };
    map.on("mousemove", over);
    map.on("click", over);
    map.on("mouseout", () => point(""));
    map.on("move", fade);

    box.querySelector("[data-zoom-in]")!.addEventListener("click", () => map.zoomIn());
    box.querySelector("[data-zoom-out]")!.addEventListener("click", () => map.zoomOut());
    box.querySelector("[data-zoom-reset]")!.addEventListener("click", () => map.fitBounds(WORLD));

    map.once("load", () => {
      paint = () => {
        map.removeFeatureState({ source: SOURCE });
        const most = Math.max(1, ...hits.values());
        for (const [code, n] of hits) if (code && n) map.setFeatureState({ source: SOURCE, id: code }, { share: 0.25 + (0.75 * n) / most });
        hover = "";
      };
      paint();
      fade();
      map.once("idle", () => view.classList.add("ready"));
    });

    const sized = new ResizeObserver(() => {
      if (!view.isConnected) {
        sized.disconnect();
        map.remove();
        return;
      }
      map.resize();
      if (!view.hasAttribute("data-fade-l") && !view.hasAttribute("data-fade-t")) map.fitBounds(WORLD, { duration: 0 });
    });
    sized.observe(view);
  };

  return async (next: Map<string, number>) => {
    hits = next;
    if (!view.isConnected) return;
    if (started) return paint();
    started = true;
    try {
      await start();
    } catch (e) {
      started = false;
      fail(e as Error);
    }
  };
}
