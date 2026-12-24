import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { degrees, heatLevel, num, percent } from "./format.ts";
import { ramColor, thermalColor } from "./thermal-color.ts";
import { DEFAULT_CONFIG } from "./types.ts";
import type { AppConfig, TelemetrySnapshot, VisibilityPayload } from "./types.ts";

const RING = 2 * Math.PI * 11;
const root = document.getElementById("bar-root") as HTMLButtonElement;

/**
 * One ring with its two lines of text. It only touches the page when something visible changes:
 * the bar is on screen all day, so every avoided repaint counts.
 */
class Metric {
  private readonly item: HTMLElement;
  private readonly arc: SVGCircleElement;
  private readonly top: HTMLElement;
  private readonly sub: HTMLElement;
  private last = "";

  constructor(id: string) {
    this.item = document.getElementById(id)!;
    this.arc = this.item.querySelector<SVGCircleElement>(".ring-arc")!;
    this.top = this.item.querySelector<HTMLElement>(".metric-top")!;
    this.sub = this.item.querySelector<HTMLElement>(".metric-sub")!;
    this.arc.style.strokeDasharray = RING.toFixed(2);
    this.arc.style.strokeDashoffset = RING.toFixed(2);
  }

  set(pct: number | null, color: string, top: string, sub: string, heat: string): void {
    // Steps of 2 % are the smallest change one can see on a ring this size.
    const filled = Math.round(Math.max(0, Math.min(100, pct ?? 0)) / 2) * 2;
    const key = [filled, color, top, sub, heat].join("|");
    if (key === this.last) return;
    this.last = key;
    this.arc.style.strokeDashoffset = (RING * (1 - filled / 100)).toFixed(2);
    this.arc.style.stroke = color;
    this.top.textContent = top;
    this.sub.textContent = sub;
    this.item.dataset.heat = heat;
  }
}

const cpu = new Metric("m-cpu");
const ram = new Metric("m-ram");
const gpu = new Metric("m-gpu");

let config: AppConfig = DEFAULT_CONFIG;
let latest: TelemetrySnapshot | null = null;

function applyTheme(isDark: boolean): void {
  document.documentElement.dataset.theme = isDark ? "dark" : "light";
}

function applyConfig(cfg: AppConfig): void {
  config = cfg;
  document.documentElement.dataset.motion = cfg.motion_mode === "eco" ? "off" : "on";
  render();
}

function render(): void {
  if (!latest) return;
  const { warn_temp_c: warn, hot_temp_c: hot } = config;
  const s = latest;
  cpu.set(
    s.cpu.usage_pct,
    thermalColor(s.cpu.temp_c, warn, hot),
    // Without a temperature the load is the most useful number, so it moves up.
    s.cpu.temp_c === null ? percent(s.cpu.usage_pct) : degrees(s.cpu.temp_c),
    s.cpu.temp_c === null ? "tải" : percent(s.cpu.usage_pct),
    heatLevel(s.cpu.temp_c, warn, hot)
  );
  ram.set(
    s.ram.usage_pct,
    ramColor(s.ram.usage_pct),
    percent(s.ram.usage_pct),
    `${num(s.ram.used_gb, 1)}G`,
    s.ram.usage_pct >= 90 ? "hot" : "normal"
  );
  gpu.set(
    s.gpu.usage_pct,
    thermalColor(s.gpu.temp_c, warn, hot),
    degrees(s.gpu.temp_c),
    percent(s.gpu.usage_pct),
    heatLevel(s.gpu.temp_c, warn, hot)
  );
  const label = `CPU ${degrees(s.cpu.temp_c)} ${percent(s.cpu.usage_pct)}, RAM ${percent(s.ram.usage_pct)}, GPU ${degrees(s.gpu.temp_c)} ${percent(s.gpu.usage_pct)}`;
  if (root.getAttribute("aria-label") !== label) root.setAttribute("aria-label", label);
}

root.addEventListener("click", () => void invoke("toggle_flyout"));
root.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  void invoke("show_bar_context_menu");
});

async function init(): Promise<void> {
  await listen<TelemetrySnapshot>("telemetry-update", (e) => {
    latest = e.payload;
    render();
  });
  await listen<AppConfig>("config-updated", (e) => applyConfig(e.payload));
  await listen<boolean>("theme-changed", (e) => applyTheme(e.payload));
  await listen<VisibilityPayload>("visibility-changed", (e) => {
    if (e.payload.window === "flyout") root.classList.toggle("flyout-open", e.payload.visible);
  });
  const [cfg, dark, snap] = await Promise.all([
    invoke<AppConfig>("get_config"),
    invoke<boolean>("get_theme_is_dark"),
    invoke<TelemetrySnapshot>("get_snapshot"),
  ]);
  applyTheme(dark);
  latest = snap;
  applyConfig(cfg);
}

void init();
