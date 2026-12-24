export type SnowDensity = "off" | "light" | "normal" | "heavy";
export type MotionMode = "monitor_fps" | "eco";
export type ThemeMode = "auto" | "dark" | "light";
export type TempStatus = "ok" | "missing_pawnio" | "sensor_off" | "waiting" | "unsupported";
export type GpuStatus = "ok" | "unavailable";
export type PsuRating = "standard" | "bronze230v" | "gold" | "platinum";
export type EvnTariffMode =
  | "progressive5_tier"
  | "tier1"
  | "tier2"
  | "tier3"
  | "tier4"
  | "tier5"
  | "custom";

export interface AppConfig {
  snow_density: SnowDensity;
  motion_mode: MotionMode;
  nudge_px: number;
  refresh_ms: number;
  warn_temp_c: number;
  hot_temp_c: number;
  theme: ThemeMode;
  autostart: boolean;
  psu_watts: number;
  psu_rating: PsuRating;
  base_system_w: number;
  evn_tariff: EvnTariffMode;
  custom_vnd_per_kwh: number;
  check_updates: boolean;
}

export interface UpdateStatus {
  state: "up_to_date" | "available" | "failed";
  current_version: string;
  latest_version: string | null;
  notes: string | null;
  error: string | null;
}

export interface CpuMetrics {
  name: string;
  usage_pct: number;
  temp_c: number | null;
  max_core_temp_c: number | null;
  temp_status: TempStatus;
}

export interface RamMetrics {
  usage_pct: number;
  used_gb: number;
  total_gb: number;
  available_gb: number;
}

export interface GpuMetrics {
  name: string;
  usage_pct: number | null;
  temp_c: number | null;
  vram_used_mb: number | null;
  vram_total_mb: number | null;
  power_w: number | null;
  fan_pct: number | null;
  status: GpuStatus;
}

export interface EnergyItem {
  key: string;
  label: string;
  kwh: number;
  vnd: number;
}

export interface PowerMetrics {
  cpu_w: number;
  cpu_measured: boolean;
  gpu_w: number;
  dram_w: number | null;
  base_w: number;
  dc_total_w: number;
  wall_w: number;
  psu_efficiency_pct: number;
  today_kwh: number;
  month_kwh: number;
  year_kwh: number;
  today_vnd: number;
  month_vnd: number;
  year_vnd: number;
  effective_vnd_per_kwh: number;
  tariff_label: string;
}

export interface TelemetrySnapshot {
  timestamp_ms: number;
  cpu: CpuMetrics;
  ram: RamMetrics;
  gpu: GpuMetrics;
  power: PowerMetrics;
}

export interface EnergyHistory {
  daily: EnergyItem[];
  monthly: EnergyItem[];
  yearly: EnergyItem[];
}

/** Load in percent, oldest first. */
export interface RecentLoad {
  cpu: number[];
  ram: number[];
  gpu: number[];
}

export interface VisibilityPayload {
  window: "bar" | "flyout";
  visible: boolean;
}

export const DEFAULT_CONFIG: AppConfig = {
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
  check_updates: true,
};
