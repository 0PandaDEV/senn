type Id = { source: string; id: string };
type LngLat = { lng: number; lat: number };
type MapEvent = { point: { x: number; y: number } };
type GL = {
  on(type: string, run: (event: MapEvent) => void): void;
  once(type: string, run: () => void): void;
  getZoom(): number;
  getCanvas(): HTMLCanvasElement;
  queryRenderedFeatures(point: MapEvent["point"], options: { layers: string[] }): { properties: { c: string } }[];
  fitBounds(bounds: number[][], options?: { duration?: number; padding: number }): void;
  setFeatureState(feature: Id, state: Record<string, number | boolean>): void;
  removeFeatureState(feature: { source: string }): void;
  zoomIn(): void;
  zoomOut(): void;
  resize(): void;
  remove(): void;
  touchZoomRotate: { disableRotation(): void };
};
type Library = { Map: new (options: Record<string, unknown>) => GL; LngLat: new (lng: number, lat: number) => LngLat };

const LIBRARY = "/vendor/maplibre";
const WORLD = [
  [-180, -56],
  [180, 83],
];
const DEEPEST = 8;
const SOURCE = "world";
const TILE = 512;

const across = (lng: number) => (lng + 180) / 360;
const down = (lat: number) => (1 - Math.asinh(Math.tan((lat * Math.PI) / 180)) / Math.PI) / 2;
const longitude = (x: number) => x * 360 - 180;
const latitude = (y: number) => (Math.atan(Math.sinh(Math.PI * (1 - 2 * y))) * 180) / Math.PI;
const WEST = across(WORLD[0]![0]!);
const EAST = across(WORLD[1]![0]!);
const NORTH = down(WORLD[1]![1]!);
const SOUTH = down(WORLD[0]![1]!);
const hold = (value: number, low: number, high: number) => (low > high ? (low + high) / 2 : Math.min(high, Math.max(low, value)));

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

export function worldMap(box: HTMLElement, name: (code: string) => string, fail: (e: Error) => void, pick: (code: string) => void) {
  const view = document.createElement("div");
  view.className = "history-world";
  view.setAttribute("role", "img");
  view.setAttribute("aria-label", "Requests by country");
  box.append(view);

  let hits = new Map<string, number>();
  let paint = () => {};
  let started = false;

  const start = async () => {
    const [{ Map: Gl, LngLat: Point }] = await Promise.all([load(), styled(box)]);
    if (!view.isConnected) return;
    const style = getComputedStyle(box);
    const color = (key: string) => solid(style.getPropertyValue(key).trim());
    const land = color("--element-hover");
    const lit = color("--accent");
    const line = color("--text");
    const hovered = ["boolean", ["feature-state", "hover"], false];
    const polygons = ["==", ["geometry-type"], "Polygon"];
    const dots = ["==", ["geometry-type"], "Point"];
    const edge = () => parseFloat(getComputedStyle(document.documentElement).fontSize);
    const inner = (length: number) => Math.max(1, length - 2 * edge());
    const whole = () => Math.log2(Math.min(inner(view.clientWidth) / (EAST - WEST), inner(view.clientHeight) / (SOUTH - NORTH)) / TILE);
    const constrain = (center: LngLat, zoom: number) => {
      const next = Math.min(DEEPEST, Math.max(whole(), zoom));
      const world = TILE * 2 ** next;
      const halfWidth = inner(view.clientWidth) / 2 / world;
      const halfHeight = inner(view.clientHeight) / 2 / world;
      const x = hold(across(center.lng), WEST + halfWidth, EAST - halfWidth);
      const y = hold(down(center.lat), NORTH + halfHeight, SOUTH - halfHeight);
      return { center: new Point(longitude(x), latitude(y)), zoom: next };
    };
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
      transformConstrain: constrain,
      bounds: WORLD,
      fitBoundsOptions: { padding: edge() },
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
      map.getCanvas().style.cursor = hits.get(code) ? "pointer" : "";
    };
    map.on("mousemove", over);
    map.on("click", (event) => {
      over(event);
      if (hits.get(hover)) pick(hover);
    });
    map.on("mouseout", () => point(""));

    box.querySelector("[data-zoom-in]")!.addEventListener("click", () => map.zoomIn());
    box.querySelector("[data-zoom-out]")!.addEventListener("click", () => map.zoomOut());
    box.querySelector("[data-zoom-reset]")!.addEventListener("click", () => map.fitBounds(WORLD, { padding: edge() }));

    map.once("load", () => {
      paint = () => {
        map.removeFeatureState({ source: SOURCE });
        const most = Math.max(1, ...hits.values());
        for (const [code, n] of hits) if (code && n) map.setFeatureState({ source: SOURCE, id: code }, { share: 0.25 + (0.75 * n) / most });
        hover = "";
      };
      paint();
      map.once("idle", () => view.classList.add("ready"));
    });

    let resting = true;
    map.on("zoomend", () => (resting = map.getZoom() - whole() < 0.01));

    const sized = new ResizeObserver(() => {
      if (!view.isConnected) {
        sized.disconnect();
        map.remove();
        return;
      }
      map.resize();
      if (resting) map.fitBounds(WORLD, { duration: 0, padding: edge() });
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
