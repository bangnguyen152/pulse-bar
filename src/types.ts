export type SnowDensity = "off" | "light" | "normal" | "heavy";
export type MotionMode = "monitor_fps" | "eco";
export type ThemeMode = "auto" | "dark" | "light";
export type TempStatus = "ok" | "missing_pawnio" | "not_elevated" | "unsupported";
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
  update_dir: string;
}

export interface UpdateStatus {
  current_version: string;
  current_sha256: string;
  latest_version: string | null;
  latest_built_at: string | null;
  notes: string | null;
  has_update: boolean;
  source_dir: string;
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

export interface PeriodEnergyItem {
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
  daily_history: PeriodEnergyItem[];
  monthly_history: PeriodEnergyItem[];
  yearly_history: PeriodEnergyItem[];
}

export interface TelemetrySnapshot {
  timestamp_ms: number;
  cpu: CpuMetrics;
  ram: RamMetrics;
  gpu: GpuMetrics;
  power: PowerMetrics;
}

export interface VisibilityPayload {
  window: "bar" | "flyout";
  visible: boolean;
}
