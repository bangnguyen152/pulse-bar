import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { SmoothValue } from "./animator.ts";
import { ramColor, thermalColor } from "./thermal-color.ts";
import type { AppConfig, TelemetrySnapshot, VisibilityPayload } from "./types.ts";

const RING_CIRC = 2 * Math.PI * 11;

const barRoot = document.getElementById("bar-root") as HTMLButtonElement;
const mCpu = document.getElementById("m-cpu") as HTMLDivElement;
const mGpu = document.getElementById("m-gpu") as HTMLDivElement;
const arcCpu = document.getElementById("arc-cpu") as unknown as SVGCircleElement;
const arcRam = document.getElementById("arc-ram") as unknown as SVGCircleElement;
const arcGpu = document.getElementById("arc-gpu") as unknown as SVGCircleElement;
const valCpuTemp = document.getElementById("val-cpu-temp") as HTMLDivElement;
const valCpuUse = document.getElementById("val-cpu-use") as HTMLDivElement;
const valRamUse = document.getElementById("val-ram-use") as HTMLDivElement;
const valRamGb = document.getElementById("val-ram-gb") as HTMLDivElement;
const valGpuTemp = document.getElementById("val-gpu-temp") as HTMLDivElement;
const valGpuUse = document.getElementById("val-gpu-use") as HTMLDivElement;

for (const arc of [arcCpu, arcRam, arcGpu]) {
  arc.style.strokeDasharray = RING_CIRC.toFixed(2);
  arc.style.strokeDashoffset = RING_CIRC.toFixed(2);
}

const animCpuU = new SmoothValue(0, 9);
const animRamU = new SmoothValue(0, 9);
const animGpuU = new SmoothValue(0, 9);

let config: AppConfig = {
  snow_density: "normal",
  motion_mode: "monitor_fps",
  nudge_px: 0,
  refresh_ms: 1000,
  warn_temp_c: 70,
  hot_temp_c: 85,
  theme: "auto",
  autostart: false,
  psu_watts: 750,
  psu_rating: "bronze230v",
  base_system_w: 28,
  evn_tariff: "tier3",
  custom_vnd_per_kwh: 3126,
  update_dir: "",
};

let latest: TelemetrySnapshot | null = null;
let barVisible = true;
let rafId: number | null = null;
let lastTs = 0;

function applyTheme(isDark: boolean): void {
  document.documentElement.dataset.theme = isDark ? "dark" : "light";
}

function setRing(el: SVGCircleElement, pct: number, color: string): void {
  const clamped = Math.max(0, Math.min(100, pct));
  const offset = RING_CIRC - (clamped / 100) * RING_CIRC;
  el.style.strokeDashoffset = offset.toFixed(2);
  el.style.stroke = color;
  el.style.color = color;
}

function renderStaticText(): void {
  if (!latest) return;
  const { cpu, ram, gpu } = latest;
  const cpuCol = thermalColor(cpu.temp_c, config.warn_temp_c, config.hot_temp_c);
  const ramCol = ramColor(ram.usage_pct);
  const gpuCol = thermalColor(gpu.temp_c, config.warn_temp_c, config.hot_temp_c);

  valCpuTemp.textContent = cpu.temp_c !== null ? `${Math.round(cpu.temp_c)}°` : "—°";
  valCpuTemp.style.color = cpuCol;
  valCpuUse.textContent = `${Math.round(cpu.usage_pct)}%`;
  mCpu.classList.toggle("hot", cpu.temp_c !== null && cpu.temp_c >= config.hot_temp_c);

  valRamUse.textContent = `${Math.round(ram.usage_pct)}%`;
  valRamUse.style.color = ramCol;
  valRamGb.textContent = `${ram.used_gb.toFixed(1)}G`;

  valGpuTemp.textContent = gpu.temp_c !== null ? `${Math.round(gpu.temp_c)}°` : "—°";
  valGpuTemp.style.color = gpuCol;
  valGpuUse.textContent = gpu.usage_pct !== null ? `${Math.round(gpu.usage_pct)}%` : "—";
  mGpu.classList.toggle("hot", gpu.temp_c !== null && gpu.temp_c >= config.hot_temp_c);
}

function renderArcs(): void {
  if (!latest) return;
  const cpuCol = thermalColor(latest.cpu.temp_c, config.warn_temp_c, config.hot_temp_c);
  const ramCol = ramColor(latest.ram.usage_pct);
  const gpuCol = thermalColor(latest.gpu.temp_c, config.warn_temp_c, config.hot_temp_c);

  setRing(arcCpu, animCpuU.value, cpuCol);
  setRing(arcRam, animRamU.value, ramCol);
  setRing(arcGpu, animGpuU.value, gpuCol);
}

function stopLoop(): void {
  if (rafId !== null) {
    cancelAnimationFrame(rafId);
    rafId = null;
  }
}

function ensureLoop(): void {
  if (!barVisible || rafId !== null) return;
  if (config.motion_mode === "eco") {
    animCpuU.snap(latest?.cpu.usage_pct ?? 0);
    animRamU.snap(latest?.ram.usage_pct ?? 0);
    animGpuU.snap(latest?.gpu.usage_pct ?? 0);
    renderArcs();
    return;
  }

  lastTs = performance.now();
  const tick = (ts: number) => {
    const dt = (ts - lastTs) / 1000;
    lastTs = ts;
    animCpuU.step(dt);
    animRamU.step(dt);
    animGpuU.step(dt);
    renderArcs();

    if (!barVisible || (animCpuU.isSettled() && animRamU.isSettled() && animGpuU.isSettled())) {
      rafId = null;
      return;
    }
    rafId = requestAnimationFrame(tick);
  };
  rafId = requestAnimationFrame(tick);
}

function handleSnapshot(snap: TelemetrySnapshot): void {
  latest = snap;
  animCpuU.setTarget(snap.cpu.usage_pct);
  animRamU.setTarget(snap.ram.usage_pct);
  animGpuU.setTarget(snap.gpu.usage_pct ?? 0);
  renderStaticText();
  ensureLoop();
}

barRoot.addEventListener("click", () => {
  void invoke("toggle_flyout");
});

barRoot.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  void invoke("show_bar_context_menu");
});

async function init(): Promise<void> {
  const [cfg, dark, snap] = await Promise.all([
    invoke<AppConfig>("get_config"),
    invoke<boolean>("get_theme_is_dark"),
    invoke<TelemetrySnapshot>("get_snapshot"),
  ]);
  config = cfg;
  applyTheme(dark);
  animCpuU.snap(snap.cpu.usage_pct);
  animRamU.snap(snap.ram.usage_pct);
  animGpuU.snap(snap.gpu.usage_pct ?? 0);
  handleSnapshot(snap);
  renderArcs();

  await listen<TelemetrySnapshot>("telemetry-update", (e) => handleSnapshot(e.payload));
  await listen<AppConfig>("config-updated", (e) => {
    config = e.payload;
    renderStaticText();
    renderArcs();
  });
  await listen<boolean>("theme-changed", (e) => applyTheme(e.payload));
  await listen<VisibilityPayload>("visibility-changed", (e) => {
    if (e.payload.window === "bar") {
      barVisible = e.payload.visible;
      if (!barVisible) stopLoop();
      else ensureLoop();
    } else if (e.payload.window === "flyout") {
      barRoot.classList.toggle("flyout-open", e.payload.visible);
    }
  });
}

void init();
