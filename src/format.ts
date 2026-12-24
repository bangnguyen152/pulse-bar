import type { AppConfig, EnergyItem, TelemetrySnapshot } from "./types.ts";

const cache = new Map<number, Intl.NumberFormat>();

/** Vietnamese number format: 1.234,5 */
export function num(value: number, digits = 0): string {
  let f = cache.get(digits);
  if (!f) {
    f = new Intl.NumberFormat("vi-VN", {
      minimumFractionDigits: digits,
      maximumFractionDigits: digits,
    });
    cache.set(digits, f);
  }
  return f.format(value);
}

export const vnd = (amount: number): string => `${num(Math.round(amount))} đ`;
export const kwh = (value: number): string => `${num(value, value < 10 ? 2 : 1)} kWh`;
export const degrees = (value: number | null): string => (value === null ? "–" : `${Math.round(value)}°`);
export const percent = (value: number | null): string => (value === null ? "–" : `${Math.round(value)}%`);

export type HeatLevel = "normal" | "warm" | "hot";

export function heatLevel(temp: number | null, warn: number, hot: number): HeatLevel {
  if (temp === null || !Number.isFinite(temp)) return "normal";
  return temp >= hot ? "hot" : temp >= warn ? "warm" : "normal";
}

/** The one sentence at the top of the panel. */
export function summary(snap: TelemetrySnapshot, cfg: AppConfig): { text: string; level: HeatLevel } {
  const parts: Array<[string, number | null]> = [
    ["CPU", snap.cpu.temp_c],
    ["GPU", snap.gpu.temp_c],
  ];
  const at = (level: HeatLevel) =>
    parts.filter(([, t]) => heatLevel(t, cfg.warn_temp_c, cfg.hot_temp_c) === level).map(([n]) => n);
  const hot = at("hot");
  if (hot.length > 0) return { text: `${hot.join(" và ")} đang quá nóng`, level: "hot" };
  const warm = at("warm");
  if (warm.length > 0) return { text: `${warm.join(" và ")} đang nóng lên`, level: "warm" };
  if (snap.ram.usage_pct >= 90) return { text: "RAM sắp đầy", level: "warm" };
  if (parts.every(([, t]) => t === null)) return { text: "Đang theo dõi", level: "normal" };
  return { text: "Máy đang mát", level: "normal" };
}

/** SVG points for a 0–100 line. The newest value always sits at the right edge. */
export function sparkPoints(values: number[], capacity: number, width: number, height: number): string {
  if (values.length === 0) return "";
  const step = width / Math.max(1, capacity - 1);
  const start = width - (values.length - 1) * step;
  return values
    .map((v, i) => {
      const clamped = Number.isFinite(v) ? Math.max(0, Math.min(100, v)) : 0;
      return `${(start + i * step).toFixed(1)},${(height - 1 - (clamped / 100) * (height - 2)).toFixed(1)}`;
    })
    .join(" ");
}

export interface PowerShare {
  key: "cpu" | "gpu" | "base" | "loss";
  watts: number;
  pct: number;
}

/** Splits the wall power into what the parts use and what the power supply turns into heat. */
export function powerShares(p: TelemetrySnapshot["power"]): PowerShare[] {
  const base = p.base_w + (p.dram_w ?? 0);
  const loss = Math.max(0, p.wall_w - p.dc_total_w);
  const total = Math.max(1, p.cpu_w + p.gpu_w + base + loss);
  const share = (key: PowerShare["key"], watts: number): PowerShare => ({ key, watts, pct: (watts / total) * 100 });
  return [share("cpu", p.cpu_w), share("gpu", p.gpu_w), share("base", base), share("loss", loss)];
}

export function daysOfMonth(items: EnergyItem[], month: string): EnergyItem[] {
  return month === "all" ? items : items.filter((d) => d.key.startsWith(`${month}-`));
}
