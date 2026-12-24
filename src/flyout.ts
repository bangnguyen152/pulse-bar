import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  daysOfMonth,
  degrees,
  heatLevel,
  kwh,
  num,
  percent,
  powerShares,
  sparkPoints,
  summary,
  vnd,
} from "./format.ts";
import { SnowEngine } from "./snow.ts";
import { DEFAULT_CONFIG } from "./types.ts";
import type {
  AppConfig,
  EnergyHistory,
  RecentLoad,
  TelemetrySnapshot,
  UpdateStatus,
  VisibilityPayload,
} from "./types.ts";

type Pane = "main" | "history" | "settings";
type Tab = keyof EnergyHistory;

const RECENT = 60;
const $ = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;

const views: Record<Pane, HTMLElement> = {
  main: $("view-main"),
  history: $("view-history"),
  settings: $("view-settings"),
};
const titles: Record<Pane, string> = { main: "PulseBar", history: "Lịch sử điện", settings: "Cài đặt" };
const btnBack = $<HTMLButtonElement>("btn-back");
const btnSettings = $<HTMLButtonElement>("btn-settings");
const btnUpdate = $<HTMLButtonElement>("btn-update");
const btnApply = $<HTMLButtonElement>("btn-apply");
const btnSensor = $<HTMLButtonElement>("btn-sensor");
const btnReset = $<HTMLButtonElement>("btn-reset");
const sensorToggle = $<HTMLInputElement>("sensor");
const nudge = $<HTMLInputElement>("nudge");
const selMonth = $<HTMLSelectElement>("sel-month");
const historyList = $("history-list");
const toast = $("toast");

let config: AppConfig = DEFAULT_CONFIG;
let snow: SnowEngine;
let latest: TelemetrySnapshot | null = null;
let recent: RecentLoad = { cpu: [], ram: [], gpu: [] };
let history: EnergyHistory = { daily: [], monthly: [], yearly: [] };
let pane: Pane = "main";
let tab: Tab = "daily";
let month = "all";
let visible = false;
let installing = false;
let waitingSince = 0;
let toastTimer = 0;
let resetTimer = 0;

function text(id: string, value: string): void {
  const el = $(id);
  if (el.textContent !== value) el.textContent = value;
}

function say(message: string): void {
  toast.textContent = message;
  toast.hidden = false;
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (toast.hidden = true), Math.max(3500, message.length * 70));
}

function show(next: Pane): void {
  const from = pane;
  pane = next;
  for (const [name, view] of Object.entries(views)) view.hidden = name !== next;
  const main = next === "main";
  text("title", titles[next]);
  btnBack.hidden = main;
  btnSettings.hidden = !main;
  btnUpdate.hidden = !main;
  $("status").hidden = !main;
  views[next].scrollTop = 0;
  if (!main) btnBack.focus({ preventScroll: true });
  else if (from === "settings") btnSettings.focus({ preventScroll: true });
  else if (from === "history") $("btn-history").focus({ preventScroll: true });
  if (next === "history") void loadHistory();
  if (next === "settings") void syncSensorToggle();
  render();
}

// ---- Overview ----------------------------------------------------------------------------

interface PartView {
  model: string;
  detail: string;
  main: string;
  sub: string;
  heat: string;
  load: number[];
}

function renderPart(id: string, view: PartView): void {
  const el = $(id);
  el.dataset.heat = view.heat;
  for (const key of ["model", "detail", "main", "sub"] as const) {
    const field = el.querySelector<HTMLElement>(`[data-f="${key}"]`)!;
    if (field.textContent !== view[key]) field.textContent = view[key];
  }
  el.querySelector("polyline")!.setAttribute("points", sparkPoints(view.load, RECENT, 92, 40));
}

const join = (parts: Array<string | null>): string => parts.filter(Boolean).join(", ");

function render(): void {
  if (!latest || !visible || pane !== "main") return;
  const { cpu, ram, gpu, power } = latest;
  const { warn_temp_c: warn, hot_temp_c: hot } = config;

  const state = summary(latest, config);
  text("status", state.text);
  $("status").dataset.heat = state.level;

  renderPart("part-cpu", {
    model: cpu.name,
    detail: join([
      cpu.max_core_temp_c === null ? null : `nhân nóng nhất ${degrees(cpu.max_core_temp_c)}`,
      power.cpu_measured ? null : "số W là ước lượng",
    ]),
    main: cpu.temp_c === null ? percent(cpu.usage_pct) : degrees(cpu.temp_c),
    sub: cpu.temp_c === null ? "đang tải" : `tải ${percent(cpu.usage_pct)}`,
    heat: heatLevel(cpu.temp_c, warn, hot),
    load: recent.cpu,
  });
  renderPart("part-ram", {
    model: `${num(ram.total_gb)} GB`,
    detail: `còn trống ${num(ram.available_gb, 1)} GB`,
    main: percent(ram.usage_pct),
    sub: `${num(ram.used_gb, 1)} GB`,
    heat: ram.usage_pct >= 90 ? "warm" : "normal",
    load: recent.ram,
  });
  const vram =
    gpu.vram_used_mb !== null && gpu.vram_total_mb
      ? `VRAM ${num(gpu.vram_used_mb / 1024, 1)}/${num(gpu.vram_total_mb / 1024)} GB`
      : null;
  const available = gpu.status === "ok";
  renderPart("part-gpu", {
    model: available ? gpu.name : "Không đọc được card đồ hoạ này",
    detail: join([
      vram,
      gpu.fan_pct ? `quạt ${percent(gpu.fan_pct)}` : null,
    ]),
    main: degrees(gpu.temp_c),
    sub: available ? `tải ${percent(gpu.usage_pct)}` : "",
    heat: heatLevel(gpu.temp_c, warn, hot),
    load: available ? recent.gpu : [],
  });

  text("watts", num(power.wall_w));
  for (const share of powerShares(power)) {
    document.querySelector<HTMLElement>(`.split [data-part="${share.key}"]`)!.style.flexGrow = share.pct.toFixed(1);
    document.querySelector(`.legend [data-part="${share.key}"] .num`)!.textContent = num(share.watts);
  }
  text("today-vnd", vnd(power.today_vnd));
  text("today-kwh", kwh(power.today_kwh));
  text("month-vnd", vnd(power.month_vnd));
  text("month-kwh", kwh(power.month_kwh));
  text("year-vnd", vnd(power.year_vnd));
  text("year-kwh", kwh(power.year_kwh));
  text("tariff", `${power.tariff_label}, ${num(power.effective_vnd_per_kwh)} đ/kWh`);
  renderSensorNotice();
}

function renderSensorNotice(): void {
  const status = latest?.cpu.temp_status;
  if (status !== "waiting") waitingSince = 0;
  else if (waitingSince === 0) waitingSince = Date.now();

  let content: [string, string, string] | null = null;
  if (installing) {
    content = ["Đang cài bộ đọc nhiệt độ", "Chọn Yes ở hộp thoại của Windows.", "Chờ chút"];
  } else if (status === "sensor_off") {
    content = ["Chưa đọc được nhiệt độ CPU", "Windows sẽ hỏi quyền một lần.", "Bật"];
  } else if (status === "missing_pawnio") {
    content = ["Thiếu driver PawnIO", "Cài driver rồi mở lại bảng này.", "Tải PawnIO"];
  } else if (status === "waiting" && Date.now() - waitingSince > 15_000) {
    content = ["Bộ đọc nhiệt độ không trả lời", "Cài lại thường sẽ khắc phục được.", "Cài lại"];
  }
  $("notice-sensor").hidden = content === null;
  if (!content) return;
  text("sensor-title", content[0]);
  text("sensor-text", content[1]);
  text("btn-sensor", content[2]);
  btnSensor.disabled = installing;
}

async function setSensor(enabled: boolean): Promise<void> {
  installing = true;
  sensorToggle.disabled = true;
  renderSensorNotice();
  try {
    await invoke("set_cpu_sensor", { enabled });
    waitingSince = 0;
    say(enabled ? "Đã bật đọc nhiệt độ CPU." : "Đã gỡ bộ đọc nhiệt độ CPU.");
  } catch (err) {
    say(String(err));
  } finally {
    installing = false;
    sensorToggle.disabled = false;
    await syncSensorToggle();
    renderSensorNotice();
  }
}

async function syncSensorToggle(): Promise<void> {
  sensorToggle.checked = await invoke<boolean>("is_cpu_sensor_installed");
}

// ---- Updates -----------------------------------------------------------------------------

async function checkUpdate(force: boolean): Promise<void> {
  if (!force && !config.check_updates) return;
  btnUpdate.classList.toggle("busy", force);
  try {
    const st = await invoke<UpdateStatus>("check_update", { force });
    const available = st.state === "available";
    text("version", `v${st.current_version}`);
    btnUpdate.classList.toggle("has-news", available);
    $("notice-update").hidden = !available;
    if (available) {
      text("update-title", `Có bản ${st.latest_version}`);
      text("update-notes", st.notes ?? "Cài đặt và lịch sử điện được giữ nguyên.");
    }
    if (!force) return;
    if (st.state === "failed") say(st.error ?? "Không kiểm tra được bản mới.");
    else if (!available) say(`Bạn đang dùng bản mới nhất, v${st.current_version}.`);
  } finally {
    btnUpdate.classList.remove("busy");
  }
}

btnUpdate.addEventListener("click", () => void checkUpdate(true));

btnApply.addEventListener("click", async () => {
  btnApply.disabled = true;
  btnApply.textContent = "Đang tải";
  try {
    await invoke("apply_update");
    btnApply.textContent = "Đang mở lại";
  } catch (err) {
    say(String(err));
    btnApply.disabled = false;
    btnApply.textContent = "Cập nhật";
  }
});

// ---- History -----------------------------------------------------------------------------

async function loadHistory(): Promise<void> {
  history = await invoke<EnergyHistory>("get_energy_history");
  if (month !== "all" && !history.monthly.some((m) => m.key === month)) month = "all";
  selMonth.replaceChildren(
    new Option("Mọi tháng", "all"),
    ...history.monthly.map((m) => new Option(m.label, m.key))
  );
  renderHistory();
}

function renderHistory(): void {
  document.querySelectorAll<HTMLButtonElement>("#history-tabs button").forEach((b) => {
    b.setAttribute("aria-selected", String(b.dataset.tab === tab));
  });
  selMonth.hidden = tab !== "daily";
  selMonth.value = month;

  const items = tab === "daily" ? daysOfMonth(history.daily, month) : history[tab];
  if (items.length === 0) {
    const li = document.createElement("li");
    li.className = "empty";
    li.textContent = "Chưa có số liệu. PulseBar ghi lại điện năng từ lúc bạn mở nó.";
    historyList.replaceChildren(li);
    return;
  }
  const max = Math.max(0.001, ...items.map((i) => i.kwh));
  const span = (cls: string, content: string): HTMLSpanElement => {
    const el = document.createElement("span");
    el.className = cls;
    el.textContent = content;
    return el;
  };
  historyList.replaceChildren(
    ...items.map((item) => {
      const row = document.createElement(tab === "monthly" ? "button" : "div");
      row.className = "row";
      if (row instanceof HTMLButtonElement) {
        row.type = "button";
        row.title = "Xem từng ngày";
        row.addEventListener("click", () => {
          month = item.key;
          tab = "daily";
          renderHistory();
          historyList.scrollTop = 0;
        });
      }
      const meter = span("meter", "");
      meter.style.width = `${Math.max(1, (item.kwh / max) * 100).toFixed(1)}%`;
      row.append(span("", item.label), span("num energy", kwh(item.kwh)), span("num", vnd(item.vnd)), meter);
      const li = document.createElement("li");
      li.append(row);
      return li;
    })
  );
}

$("history-tabs").addEventListener("click", (e) => {
  const wanted = (e.target as HTMLElement).closest("button")?.dataset.tab;
  if (!wanted) return;
  tab = wanted as Tab;
  renderHistory();
});
selMonth.addEventListener("change", () => {
  month = selMonth.value;
  renderHistory();
});

// ---- Settings ----------------------------------------------------------------------------

function syncSettings(): void {
  document.querySelectorAll<HTMLElement>("[data-setting]").forEach((group) => {
    const current = String(config[group.dataset.setting as keyof AppConfig]);
    group.querySelectorAll("button").forEach((b) => {
      b.setAttribute("aria-pressed", String(b.dataset.val === current));
    });
  });
  document.querySelectorAll<HTMLInputElement>("[data-num]").forEach((el) => {
    el.value = String(config[el.dataset.num as keyof AppConfig]);
  });
  document.querySelectorAll<HTMLSelectElement>("[data-select]").forEach((el) => {
    el.value = String(config[el.dataset.select as keyof AppConfig]);
  });
  document.querySelectorAll<HTMLInputElement>("[data-toggle]").forEach((el) => {
    el.checked = Boolean(config[el.dataset.toggle as keyof AppConfig]);
  });
  $("custom-field").hidden = config.evn_tariff !== "custom";
  nudge.value = String(config.nudge_px);
  text("nudge-val", String(config.nudge_px));
}

function applyConfig(next: AppConfig): void {
  config = next;
  snow.setDensity(config.snow_density);
  snow.setMotionMode(config.motion_mode);
  if (visible) snow.start();
  syncSettings();
  render();
}

async function save(patch: Partial<AppConfig>): Promise<void> {
  try {
    applyConfig(await invoke<AppConfig>("update_config", { cfg: { ...config, ...patch } }));
  } catch (err) {
    syncSettings();
    say(String(err));
  }
}

document.querySelectorAll<HTMLElement>("[data-setting]").forEach((group) => {
  group.addEventListener("click", (e) => {
    const val = (e.target as HTMLElement).closest("button")?.dataset.val;
    if (val === undefined) return;
    const key = group.dataset.setting as keyof AppConfig;
    void save({ [key]: key === "refresh_ms" ? Number(val) : val });
  });
});
document.querySelectorAll<HTMLInputElement>("[data-num]").forEach((el) => {
  el.addEventListener("change", () => {
    const value = Math.round(Number(el.value));
    const { min, max } = el;
    if (el.value === "" || value < Number(min) || value > Number(max)) {
      syncSettings();
      say(`Nhập số từ ${num(Number(min))} đến ${num(Number(max))}.`);
      return;
    }
    void save({ [el.dataset.num as keyof AppConfig]: value });
  });
});
document.querySelectorAll<HTMLSelectElement>("[data-select]").forEach((el) => {
  el.addEventListener("change", () => void save({ [el.dataset.select as keyof AppConfig]: el.value }));
});
document.querySelectorAll<HTMLInputElement>("[data-toggle]").forEach((el) => {
  el.addEventListener("change", () => void save({ [el.dataset.toggle as keyof AppConfig]: el.checked }));
});
nudge.addEventListener("input", () => text("nudge-val", nudge.value));
nudge.addEventListener("change", () => void save({ nudge_px: Number(nudge.value) }));
$("btn-nudge-reset").addEventListener("click", () => void save({ nudge_px: 0 }));

function disarmReset(): void {
  window.clearTimeout(resetTimer);
  btnReset.classList.remove("danger");
  btnReset.textContent = "Xoá lịch sử";
}

// Clearing months of history takes two clicks, and the old file is kept as a copy.
btnReset.addEventListener("click", async () => {
  if (!btnReset.classList.contains("danger")) {
    btnReset.classList.add("danger");
    btnReset.textContent = "Bấm lần nữa để xoá";
    resetTimer = window.setTimeout(disarmReset, 4000);
    return;
  }
  disarmReset();
  try {
    latest = await invoke<TelemetrySnapshot>("reset_energy_stats");
    say("Đã xoá lịch sử điện. Một bản sao vẫn nằm trong thư mục dữ liệu.");
  } catch (err) {
    say(String(err));
  }
});

sensorToggle.addEventListener("change", () => void setSensor(sensorToggle.checked));
btnSensor.addEventListener("click", () => {
  if (latest?.cpu.temp_status === "missing_pawnio") void invoke("open_pawnio_website");
  else void setSensor(true);
});
btnBack.addEventListener("click", () => show("main"));
btnSettings.addEventListener("click", () => show("settings"));
$("btn-history").addEventListener("click", () => show("history"));
$("btn-folder").addEventListener("click", () => void invoke("open_energy_folder"));
$("btn-reanchor").addEventListener("click", () => void invoke("reanchor_bar"));
$("btn-exit").addEventListener("click", () => void invoke("exit_app"));

window.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if (pane === "main") void invoke("hide_flyout");
  else show("main");
});
window.addEventListener("contextmenu", (e) => e.preventDefault());

// ---- Start -------------------------------------------------------------------------------

function applyTheme(isDark: boolean): void {
  document.documentElement.dataset.theme = isDark ? "dark" : "light";
  snow.setDarkTheme(isDark);
}

function onReading(snap: TelemetrySnapshot): void {
  const isNew = latest?.timestamp_ms !== snap.timestamp_ms;
  latest = snap;
  if (!visible) return;
  if (isNew) {
    const push = (list: number[], value: number | null) => {
      list.push(value ?? 0);
      if (list.length > RECENT) list.shift();
    };
    push(recent.cpu, snap.cpu.usage_pct);
    push(recent.ram, snap.ram.usage_pct);
    push(recent.gpu, snap.gpu.usage_pct);
  }
  render();
}

async function onVisibility(next: boolean): Promise<void> {
  visible = next;
  if (!next) {
    snow.stop();
    toast.hidden = true;
    disarmReset();
    // A permission dialog also closes the panel; keep the page for when it comes back.
    if (!installing && pane !== "main") show("main");
    return;
  }
  snow.start();
  render();
  recent = await invoke<RecentLoad>("get_recent_load");
  render();
  const notice = await invoke<string | null>("take_startup_notice");
  if (notice) say(notice);
  void checkUpdate(false);
}

async function init(): Promise<void> {
  snow = new SnowEngine($<HTMLCanvasElement>("snow"), config.snow_density, config.motion_mode);
  await listen<TelemetrySnapshot>("telemetry-update", (e) => onReading(e.payload));
  await listen<AppConfig>("config-updated", (e) => applyConfig(e.payload));
  await listen<boolean>("theme-changed", (e) => applyTheme(e.payload));
  await listen<number>("update-progress", (e) => {
    btnApply.textContent = `Đang tải ${e.payload}%`;
  });
  await listen("open-settings", () => show("settings"));
  await listen<VisibilityPayload>("visibility-changed", (e) => {
    if (e.payload.window === "flyout") void onVisibility(e.payload.visible);
  });

  const [cfg, dark, snap, version] = await Promise.all([
    invoke<AppConfig>("get_config"),
    invoke<boolean>("get_theme_is_dark"),
    invoke<TelemetrySnapshot>("get_snapshot"),
    invoke<string>("get_version"),
  ]);
  applyTheme(dark);
  latest = snap;
  text("version", `v${version}`);
  applyConfig(cfg);
  show("main");
}

void init();
