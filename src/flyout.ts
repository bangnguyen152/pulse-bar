import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { SmoothValue } from "./animator.ts";
import { SnowEngine } from "./snow.ts";
import { ramColor, systemHealthLabel, thermalColor } from "./thermal-color.ts";
import type {
  AppConfig,
  EvnTariffMode,
  MotionMode,
  PsuRating,
  SnowDensity,
  TelemetrySnapshot,
  ThemeMode,
  UpdateStatus,
  VisibilityPayload,
} from "./types.ts";

const SEMI_R = 38;
const SEMI_CX = 50;
const SEMI_CY = 52;
const SEMI_LEN = Math.PI * SEMI_R;

const auroraGlow = document.getElementById("aurora-glow") as HTMLDivElement;
const snowCanvas = document.getElementById("snow-canvas") as HTMLCanvasElement;
const liveDot = document.getElementById("live-dot") as HTMLSpanElement;
const healthPill = document.getElementById("health-pill") as HTMLSpanElement;
const btnUpdate = document.getElementById("btn-update") as HTMLButtonElement;
const updateDot = document.getElementById("update-dot") as HTMLSpanElement;
const globalToast = document.getElementById("global-toast") as HTMLDivElement;
const btnSettings = document.getElementById("btn-settings") as HTMLButtonElement;
const txtVersionFoot = document.getElementById("txt-version-foot") as HTMLDivElement;
const viewMain = document.getElementById("view-main") as HTMLElement;
const viewHistory = document.getElementById("view-history") as HTMLElement;
const viewSettings = document.getElementById("view-settings") as HTMLElement;

const sensorBanner = document.getElementById("sensor-banner") as HTMLDivElement;
const bannerText = document.getElementById("banner-text") as HTMLDivElement;
const bannerActions = document.getElementById("banner-actions") as HTMLDivElement;

const fgArcCpu = document.getElementById("fg-arc-cpu") as unknown as SVGPathElement;
const fgTipCpu = document.getElementById("fg-tip-cpu") as unknown as SVGCircleElement;
const fgCpuTemp = document.getElementById("fg-cpu-temp") as unknown as SVGTextElement;
const fgCpuUse = document.getElementById("fg-cpu-use") as unknown as SVGTextElement;
const hwCpuName = document.getElementById("hw-cpu-name") as HTMLDivElement;

const fgArcRam = document.getElementById("fg-arc-ram") as unknown as SVGPathElement;
const fgTipRam = document.getElementById("fg-tip-ram") as unknown as SVGCircleElement;
const fgRamGb = document.getElementById("fg-ram-gb") as unknown as SVGTextElement;
const fgRamUse = document.getElementById("fg-ram-use") as unknown as SVGTextElement;
const hwRamTotal = document.getElementById("hw-ram-total") as HTMLDivElement;

const fgArcGpu = document.getElementById("fg-arc-gpu") as unknown as SVGPathElement;
const fgTipGpu = document.getElementById("fg-tip-gpu") as unknown as SVGCircleElement;
const fgGpuTemp = document.getElementById("fg-gpu-temp") as unknown as SVGTextElement;
const fgGpuUse = document.getElementById("fg-gpu-use") as unknown as SVGTextElement;
const hwGpuName = document.getElementById("hw-gpu-name") as HTMLDivElement;

const txtVram = document.getElementById("txt-vram") as HTMLSpanElement;
const progVram = document.getElementById("prog-vram") as HTMLDivElement;
const txtRamDetail = document.getElementById("txt-ram-detail") as HTMLSpanElement;
const progRam = document.getElementById("prog-ram") as HTMLDivElement;
const txtCpuExtra = document.getElementById("txt-cpu-extra") as HTMLSpanElement;
const txtGpuExtra = document.getElementById("txt-gpu-extra") as HTMLSpanElement;

// Power & EVN DOM
const btnOpenHistory = document.getElementById("btn-open-history") as HTMLButtonElement;
const txtWallW = document.getElementById("txt-wall-w") as HTMLSpanElement;
const txtPowerBreak = document.getElementById("txt-power-break") as HTMLDivElement;
const txtTodayVnd = document.getElementById("txt-today-vnd") as HTMLDivElement;
const txtTodayKwh = document.getElementById("txt-today-kwh") as HTMLDivElement;
const txtMonthVnd = document.getElementById("txt-month-vnd") as HTMLDivElement;
const txtMonthKwh = document.getElementById("txt-month-kwh") as HTMLDivElement;
const txtYearVnd = document.getElementById("txt-year-vnd") as HTMLDivElement;
const txtYearKwh = document.getElementById("txt-year-kwh") as HTMLDivElement;
const txtTariffFoot = document.getElementById("txt-tariff-foot") as HTMLDivElement;

// History Pane DOM
const txtHistoryTariff = document.getElementById("txt-history-tariff") as HTMLDivElement;
const historyTabs = document.getElementById("history-tabs") as HTMLDivElement;
const histCurMonthVnd = document.getElementById("hist-cur-month-vnd") as HTMLElement;
const histCurMonthKwh = document.getElementById("hist-cur-month-kwh") as HTMLSpanElement;
const histCurYearVnd = document.getElementById("hist-cur-year-vnd") as HTMLElement;
const histCurYearKwh = document.getElementById("hist-cur-year-kwh") as HTMLSpanElement;
const historyMonthFilterWrap = document.getElementById("history-month-filter-wrap") as HTMLDivElement;
const selHistoryMonth = document.getElementById("sel-history-month") as HTMLSelectElement;
const historyList = document.getElementById("history-list") as HTMLDivElement;
const btnOpenEnergyDir = document.getElementById("btn-open-energy-dir") as HTMLButtonElement;

// Settings DOM
const inpNudge = document.getElementById("inp-nudge") as HTMLInputElement;
const valNudge = document.getElementById("val-nudge") as HTMLSpanElement;
const btnResetNudge = document.getElementById("btn-reset-nudge") as HTMLButtonElement;
const inpWarn = document.getElementById("inp-warn") as HTMLInputElement;
const inpHot = document.getElementById("inp-hot") as HTMLInputElement;
const selEvn = document.getElementById("sel-evn") as HTMLSelectElement;
const btnResetEnergy = document.getElementById("btn-reset-energy") as HTMLButtonElement;
const customPriceWrap = document.getElementById("custom-price-wrap") as HTMLDivElement;
const inpCustomVnd = document.getElementById("inp-custom-vnd") as HTMLInputElement;
const inpPsuW = document.getElementById("inp-psu-w") as HTMLInputElement;
const selPsuRating = document.getElementById("sel-psu-rating") as HTMLSelectElement;
const inpAutostart = document.getElementById("inp-autostart") as HTMLInputElement;
const inpUpdateSource = document.getElementById("inp-update-source") as HTMLInputElement;
const settingsToast = document.getElementById("settings-toast") as HTMLDivElement;
const btnReanchor = document.getElementById("btn-reanchor") as HTMLButtonElement;
const btnExit = document.getElementById("btn-exit") as HTMLButtonElement;

for (const arc of [fgArcCpu, fgArcRam, fgArcGpu]) {
  arc.style.strokeDasharray = SEMI_LEN.toFixed(2);
  arc.style.strokeDashoffset = SEMI_LEN.toFixed(2);
}

const animCpu = new SmoothValue(0, 8.5);
const animRam = new SmoothValue(0, 8.5);
const animGpu = new SmoothValue(0, 8.5);
const animVram = new SmoothValue(0, 8.5);

let snow: SnowEngine;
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

let latestUpdate: UpdateStatus | null = null;

type ActivePane = "main" | "history" | "settings";
type HistoryTab = "daily" | "monthly" | "yearly";
let latest: TelemetrySnapshot | null = null;
let flyoutVisible = false;
let activePane: ActivePane = "main";
let historyTab: HistoryTab = "daily";
let selectedMonthFilter = "all";
let rafId: number | null = null;
let lastTs = 0;
let toastTimer: number | null = null;

function applyTheme(isDark: boolean): void {
  document.documentElement.dataset.theme = isDark ? "dark" : "light";
  snow?.setDarkTheme(isDark);
}

function setActivePane(pane: ActivePane): void {
  activePane = pane;
  viewMain.classList.toggle("is-active", pane === "main");
  viewHistory.classList.toggle("is-active", pane === "history");
  viewSettings.classList.toggle("is-active", pane === "settings");
  const isSub = pane !== "main";
  btnSettings.textContent = isSub ? "←" : "⚙";
  btnSettings.title = isSub ? "Quay lại" : "Cài đặt";
  if (pane === "history") {
    renderHistoryPane();
  }
}

function formatVnd(amount: number): string {
  return `${Math.round(amount).toLocaleString("vi-VN")} đ`;
}

function showToast(msg: string): void {
  globalToast.textContent = msg;
  globalToast.classList.remove("hidden");
  settingsToast.textContent = msg;
  settingsToast.classList.add("hidden");
  if (toastTimer !== null) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    globalToast.classList.add("hidden");
  }, 3400);
}

async function refreshUpdateStatus(notifyIfUpToDate = false): Promise<UpdateStatus | null> {
  try {
    const st = await invoke<UpdateStatus>("check_update");
    latestUpdate = st;
    txtVersionFoot.textContent = `Phiên bản v${st.current_version} · Portable Offline`;
    btnUpdate.classList.toggle("has-update", st.has_update);
    updateDot.classList.toggle("hidden", !st.has_update);
    if (st.has_update) {
      const ver = st.latest_version ? `v${st.latest_version}` : "bản mới";
      const note = st.notes ? ` (${st.notes})` : "";
      btnUpdate.title = `Có bản cập nhật ${ver}${note} — Bấm để cập nhật ngay!`;
    } else {
      btnUpdate.title = `Đang ở bản mới nhất (v${st.current_version}) — Bấm để kiểm tra lại`;
      if (notifyIfUpToDate) {
        showToast(`Bạn đang dùng phiên bản mới nhất (v${st.current_version}).`);
      }
    }
    return st;
  } catch {
    return null;
  }
}

function setSemiGauge(
  arc: SVGPathElement,
  tip: SVGCircleElement,
  pct: number,
  color: string
): void {
  const clamped = Math.max(0, Math.min(100, pct));
  const offset = SEMI_LEN - (clamped / 100) * SEMI_LEN;
  arc.style.strokeDashoffset = offset.toFixed(2);
  arc.style.stroke = color;
  arc.style.filter = `drop-shadow(0 0 6px ${color}55)`;

  const angle = (clamped / 100) * Math.PI;
  const tx = SEMI_CX - SEMI_R * Math.cos(angle);
  const ty = SEMI_CY - SEMI_R * Math.sin(angle);
  tip.setAttribute("cx", tx.toFixed(1));
  tip.setAttribute("cy", ty.toFixed(1));
  tip.style.filter = `drop-shadow(0 0 5px ${color})`;
}

function renderBanner(snap: TelemetrySnapshot): void {
  const status = snap.cpu.temp_status;
  if (status === "ok") {
    sensorBanner.classList.add("hidden");
    return;
  }
  sensorBanner.classList.remove("hidden");
  bannerActions.innerHTML = "";

  if (status === "not_elevated") {
    bannerText.textContent = "Cần quyền Admin để đọc °C & W của CPU";
    const btnAdmin = document.createElement("button");
    btnAdmin.className = "banner-btn";
    btnAdmin.textContent = "Chạy quyền Admin";
    btnAdmin.onclick = async () => {
      try {
        await invoke("restart_as_admin");
      } catch (err) {
        showToast(String(err));
      }
    };
    bannerActions.appendChild(btnAdmin);
  } else if (status === "missing_pawnio") {
    bannerText.textContent = "Thiếu driver PawnIO để đọc °C CPU";
    const btnDl = document.createElement("button");
    btnDl.className = "banner-btn";
    btnDl.textContent = "Tải PawnIO";
    btnDl.onclick = () => void invoke("open_pawnio_website");

    const btnRecheck = document.createElement("button");
    btnRecheck.className = "banner-btn";
    btnRecheck.textContent = "Kiểm tra";
    btnRecheck.onclick = async () => {
      const fresh = await invoke<TelemetrySnapshot>("recheck_sensors");
      handleSnapshot(fresh);
    };
    bannerActions.append(btnDl, btnRecheck);
  } else {
    bannerText.textContent = "Cảm biến nhiệt CPU chưa phản hồi";
  }
}

function renderMetricsText(): void {
  if (!latest) return;
  const { cpu, ram, gpu } = latest;
  const cpuCol = thermalColor(cpu.temp_c, config.warn_temp_c, config.hot_temp_c);
  const ramCol = ramColor(ram.usage_pct);
  const gpuCol = thermalColor(gpu.temp_c, config.warn_temp_c, config.hot_temp_c);
  const health = systemHealthLabel(
    cpu.temp_c,
    gpu.temp_c,
    config.warn_temp_c,
    config.hot_temp_c
  );

  healthPill.textContent = health.text;
  healthPill.style.color = health.color;
  healthPill.style.backgroundColor = `${health.color}22`;
  liveDot.style.backgroundColor = health.color;
  liveDot.style.boxShadow = `0 0 8px ${health.color}`;
  auroraGlow.style.background = `radial-gradient(ellipse at 50% 0%, ${health.color}36, transparent 70%)`;

  fgCpuTemp.textContent = cpu.temp_c !== null ? `${Math.round(cpu.temp_c)}°C` : "—°C";
  fgCpuTemp.style.fill = cpuCol;
  fgCpuUse.textContent = `${Math.round(cpu.usage_pct)}%`;
  hwCpuName.textContent = cpu.name;

  fgRamGb.textContent = `${ram.used_gb.toFixed(1)}G`;
  fgRamGb.style.fill = ramCol;
  fgRamUse.textContent = `${Math.round(ram.usage_pct)}%`;
  hwRamTotal.textContent = `${ram.total_gb.toFixed(0)} GB`;

  fgGpuTemp.textContent = gpu.temp_c !== null ? `${Math.round(gpu.temp_c)}°C` : "—°C";
  fgGpuTemp.style.fill = gpuCol;
  fgGpuUse.textContent = gpu.usage_pct !== null ? `${Math.round(gpu.usage_pct)}%` : "—";
  hwGpuName.textContent = gpu.name;

  if (gpu.vram_used_mb !== null && gpu.vram_total_mb !== null && gpu.vram_total_mb > 0) {
    const usedG = gpu.vram_used_mb / 1024;
    const totG = gpu.vram_total_mb / 1024;
    const vPct = Math.round((gpu.vram_used_mb / gpu.vram_total_mb) * 100);
    txtVram.textContent = `${usedG.toFixed(1)} / ${totG.toFixed(1)} GB (${vPct}%)`;
  } else {
    txtVram.textContent = "Không khả dụng";
  }

  txtRamDetail.textContent = `Dùng ${ram.used_gb.toFixed(1)} GB · Trống ${ram.available_gb.toFixed(1)} GB`;

  txtCpuExtra.textContent =
    cpu.max_core_temp_c !== null
      ? `Đỉnh nhân CPU: ${Math.round(cpu.max_core_temp_c)}°C`
      : "Đỉnh nhân CPU: —";

  if (gpu.status === "unavailable") {
    txtGpuExtra.textContent = "GPU: Không khả dụng";
  } else {
    const gpuParts: string[] = [];
    if (gpu.power_w !== null) gpuParts.push(`${Math.round(gpu.power_w)}W`);
    if (gpu.fan_pct !== null) gpuParts.push(`Quạt ${gpu.fan_pct}%`);
    txtGpuExtra.textContent = gpuParts.length > 0 ? `GPU: ${gpuParts.join(" · ")}` : "GPU: NVML";
  }

  // Power & EVN Electricity Cost
  const p = latest.power;
  txtWallW.textContent = `~${Math.round(p.wall_w)} W`;
  const cpuTag = p.cpu_measured ? "" : " (ước)";
  txtPowerBreak.textContent = `CPU ${Math.round(p.cpu_w)}W${cpuTag} · GPU ${Math.round(p.gpu_w)}W · Nền ${Math.round(p.base_w)}W · PSU ${Math.round(p.psu_efficiency_pct)}%`;
  txtTodayVnd.textContent = formatVnd(p.today_vnd);
  txtTodayKwh.textContent = `${p.today_kwh.toFixed(3)} kWh`;
  txtMonthVnd.textContent = formatVnd(p.month_vnd);
  txtMonthKwh.textContent = `${p.month_kwh.toFixed(2)} kWh`;
  txtYearVnd.textContent = formatVnd(p.year_vnd);
  txtYearKwh.textContent = `${p.year_kwh.toFixed(2)} kWh`;
  txtTariffFoot.textContent = `${p.tariff_label} · ${p.effective_vnd_per_kwh.toLocaleString("vi-VN")} đ/kWh · PSU ${config.psu_watts}W`;

  if (activePane === "history") {
    renderHistoryPane();
  }

  renderBanner(latest);
}

function setHistoryTab(tab: HistoryTab): void {
  historyTab = tab;
  historyTabs.querySelectorAll<HTMLButtonElement>("button").forEach((b) => {
    b.classList.toggle("active", b.dataset.htab === tab);
  });
  renderHistoryPane();
}

function renderHistoryPane(): void {
  if (!latest) return;
  const p = latest.power;
  txtHistoryTariff.textContent = `${p.tariff_label} · ${p.effective_vnd_per_kwh.toLocaleString("vi-VN")} đ/kWh`;
  histCurMonthVnd.textContent = formatVnd(p.month_vnd);
  histCurMonthKwh.textContent = `${p.month_kwh.toFixed(3)} kWh`;
  histCurYearVnd.textContent = formatVnd(p.year_vnd);
  histCurYearKwh.textContent = `${p.year_kwh.toFixed(3)} kWh`;

  // Populate month filter dropdown from recorded months
  const monthOpts = p.monthly_history ?? [];
  const wantedVal =
    selectedMonthFilter !== "all" && monthOpts.some((m) => m.key === selectedMonthFilter)
      ? selectedMonthFilter
      : "all";
  selectedMonthFilter = wantedVal;
  const existingKeys = Array.from(selHistoryMonth.options).map((o) => o.value).join(",");
  const nextKeys = ["all", ...monthOpts.map((m) => m.key)].join(",");
  if (existingKeys !== nextKeys) {
    selHistoryMonth.innerHTML =
      `<option value="all">Tất cả các ngày</option>` +
      monthOpts.map((m) => `<option value="${m.key}">${m.label}</option>`).join("");
  }
  selHistoryMonth.value = selectedMonthFilter;
  historyMonthFilterWrap.classList.toggle("hidden", historyTab !== "daily");

  let items =
    historyTab === "daily"
      ? p.daily_history ?? []
      : historyTab === "monthly"
        ? p.monthly_history ?? []
        : p.yearly_history ?? [];

  if (historyTab === "daily" && selectedMonthFilter !== "all") {
    items = items.filter((d) => d.key.startsWith(`${selectedMonthFilter}-`));
  }

  if (items.length === 0) {
    historyList.innerHTML = `<div class="history-empty">Chưa có dữ liệu cho khoảng thời gian này.</div>`;
    return;
  }
  const maxKwh = Math.max(0.001, ...items.map((i) => i.kwh));
  const clickable = historyTab === "monthly";
  historyList.innerHTML = items
    .map((item) => {
      const pct = Math.max(4, Math.min(100, (item.kwh / maxKwh) * 100));
      const kwhStr = item.kwh < 1 ? item.kwh.toFixed(3) : item.kwh.toFixed(2);
      const hint = clickable ? ` <span class="history-row-kwh">›</span>` : "";
      return `
        <div class="history-row${clickable ? " clickable" : ""}" ${clickable ? `data-drill-month="${item.key}" title="Bấm để xem chi tiết từng ngày trong ${item.label}"` : ""}>
          <div class="history-row-head">
            <span class="history-row-label">${item.label}${hint}</span>
            <div class="history-row-val">
              <span class="history-row-kwh">${kwhStr} kWh</span>
              <span class="history-row-vnd">${formatVnd(item.vnd)}</span>
            </div>
          </div>
          <div class="history-bar-track">
            <div class="history-bar-fill" style="width:${pct.toFixed(1)}%"></div>
          </div>
        </div>
      `;
    })
    .join("");
}

function renderAnimatedGauges(): void {
  if (!latest) return;
  const cpuCol = thermalColor(latest.cpu.temp_c, config.warn_temp_c, config.hot_temp_c);
  const ramCol = ramColor(latest.ram.usage_pct);
  const gpuCol = thermalColor(latest.gpu.temp_c, config.warn_temp_c, config.hot_temp_c);

  setSemiGauge(fgArcCpu, fgTipCpu, animCpu.value, cpuCol);
  setSemiGauge(fgArcRam, fgTipRam, animRam.value, ramCol);
  setSemiGauge(fgArcGpu, fgTipGpu, animGpu.value, gpuCol);

  progVram.style.width = `${Math.max(0, Math.min(100, animVram.value)).toFixed(1)}%`;
  progVram.style.backgroundColor = gpuCol;
  progVram.style.boxShadow = `0 0 8px ${gpuCol}55`;

  progRam.style.width = `${Math.max(0, Math.min(100, animRam.value)).toFixed(1)}%`;
  progRam.style.backgroundColor = ramCol;
  progRam.style.boxShadow = `0 0 8px ${ramCol}55`;
}

function stopGaugeLoop(): void {
  if (rafId !== null) {
    cancelAnimationFrame(rafId);
    rafId = null;
  }
}

function ensureGaugeLoop(): void {
  if (!flyoutVisible || rafId !== null) return;
  if (config.motion_mode === "eco") {
    if (latest) {
      const vPct =
        latest.gpu.vram_used_mb !== null && latest.gpu.vram_total_mb
          ? (latest.gpu.vram_used_mb / latest.gpu.vram_total_mb) * 100
          : 0;
      animCpu.snap(latest.cpu.usage_pct);
      animRam.snap(latest.ram.usage_pct);
      animGpu.snap(latest.gpu.usage_pct ?? 0);
      animVram.snap(vPct);
      renderAnimatedGauges();
    }
    return;
  }
  lastTs = performance.now();
  const loop = (ts: number) => {
    const dt = (ts - lastTs) / 1000;
    lastTs = ts;
    animCpu.step(dt);
    animRam.step(dt);
    animGpu.step(dt);
    animVram.step(dt);
    renderAnimatedGauges();

    if (
      !flyoutVisible ||
      (animCpu.isSettled() && animRam.isSettled() && animGpu.isSettled() && animVram.isSettled())
    ) {
      rafId = null;
      return;
    }
    rafId = requestAnimationFrame(loop);
  };
  rafId = requestAnimationFrame(loop);
}

function handleSnapshot(snap: TelemetrySnapshot): void {
  latest = snap;
  animCpu.setTarget(snap.cpu.usage_pct);
  animRam.setTarget(snap.ram.usage_pct);
  animGpu.setTarget(snap.gpu.usage_pct ?? 0);
  const vPct =
    snap.gpu.vram_used_mb !== null && snap.gpu.vram_total_mb
      ? (snap.gpu.vram_used_mb / snap.gpu.vram_total_mb) * 100
      : 0;
  animVram.setTarget(vPct);
  renderMetricsText();
  if (flyoutVisible) {
    ensureGaugeLoop();
  } else {
    animCpu.snap(snap.cpu.usage_pct);
    animRam.snap(snap.ram.usage_pct);
    animGpu.snap(snap.gpu.usage_pct ?? 0);
    animVram.snap(vPct);
    renderAnimatedGauges();
  }
}

function syncSettingsUi(): void {
  document.querySelectorAll<HTMLDivElement>(".seg-control").forEach((group) => {
    const key = group.dataset.setting as keyof AppConfig;
    const current = String(config[key]);
    group.querySelectorAll<HTMLButtonElement>("button").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.val === current);
    });
  });
  inpNudge.value = String(config.nudge_px);
  valNudge.textContent = `${config.nudge_px}px`;
  inpWarn.value = String(config.warn_temp_c);
  inpHot.value = String(config.hot_temp_c);
  selEvn.value = config.evn_tariff;
  customPriceWrap.classList.toggle("hidden", config.evn_tariff !== "custom");
  inpCustomVnd.value = String(config.custom_vnd_per_kwh);
  inpPsuW.value = String(config.psu_watts);
  selPsuRating.value = config.psu_rating;
  inpAutostart.checked = config.autostart;
  inpUpdateSource.value = config.update_dir ?? "";
}

async function savePatch(patch: Partial<AppConfig>): Promise<void> {
  const next: AppConfig = { ...config, ...patch };
  try {
    const saved = await invoke<AppConfig>("update_config", { cfg: next });
    config = saved;
    snow.setDensity(config.snow_density);
    snow.setMotionMode(config.motion_mode);
    if (flyoutVisible && config.snow_density !== "off") {
      snow.start();
    }
    syncSettingsUi();
    renderMetricsText();
    renderAnimatedGauges();
  } catch (err) {
    syncSettingsUi();
    showToast(String(err));
  }
}

// Event wiring
btnUpdate.addEventListener("click", async () => {
  btnUpdate.classList.add("spinning");
  try {
    const st = await refreshUpdateStatus(false);
    if (!st || !st.has_update) {
      showToast(
        `Bạn đang dùng phiên bản mới nhất (v${st?.current_version ?? latestUpdate?.current_version ?? "1.1.0"}).`
      );
      return;
    }
    const ver = st.latest_version ? `v${st.latest_version}` : "bản mới nhất";
    showToast(`Đang cập nhật lên ${ver} và tự khởi động lại...`);
    await invoke("apply_update");
  } catch (err) {
    showToast(String(err));
  } finally {
    btnUpdate.classList.remove("spinning");
  }
});

btnSettings.addEventListener("click", () => {
  if (activePane !== "main") {
    setActivePane("main");
  } else {
    setActivePane("settings");
  }
});

btnOpenHistory.addEventListener("click", () => {
  setActivePane("history");
});

historyTabs.addEventListener("click", (e) => {
  const btn = (e.target as HTMLElement).closest("button");
  if (!btn || !btn.dataset.htab) return;
  setHistoryTab(btn.dataset.htab as HistoryTab);
});

selHistoryMonth.addEventListener("change", () => {
  selectedMonthFilter = selHistoryMonth.value;
  renderHistoryPane();
});

historyList.addEventListener("click", (e) => {
  const row = (e.target as HTMLElement).closest<HTMLElement>("[data-drill-month]");
  if (!row || !row.dataset.drillMonth) return;
  selectedMonthFilter = row.dataset.drillMonth;
  setHistoryTab("daily");
});

btnOpenEnergyDir.addEventListener("click", () => {
  void invoke("open_energy_folder");
});

document.querySelectorAll<HTMLDivElement>(".seg-control").forEach((group) => {
  const key = group.dataset.setting as keyof AppConfig;
  group.addEventListener("click", (e) => {
    const btn = (e.target as HTMLElement).closest("button");
    if (!btn || !btn.dataset.val) return;
    if (key === "snow_density") {
      void savePatch({ snow_density: btn.dataset.val as SnowDensity });
    } else if (key === "motion_mode") {
      void savePatch({ motion_mode: btn.dataset.val as MotionMode });
    } else if (key === "refresh_ms") {
      void savePatch({ refresh_ms: Number(btn.dataset.val) });
    } else if (key === "theme") {
      void savePatch({ theme: btn.dataset.val as ThemeMode });
    }
  });
});

inpNudge.addEventListener("input", () => {
  valNudge.textContent = `${inpNudge.value}px`;
});
inpNudge.addEventListener("change", () => {
  void savePatch({ nudge_px: Number(inpNudge.value) });
});
btnResetNudge.addEventListener("click", () => {
  void savePatch({ nudge_px: 0 });
});

inpWarn.addEventListener("change", () => {
  void savePatch({ warn_temp_c: Number(inpWarn.value) });
});
inpHot.addEventListener("change", () => {
  void savePatch({ hot_temp_c: Number(inpHot.value) });
});

selEvn.addEventListener("change", () => {
  const mode = selEvn.value as EvnTariffMode;
  customPriceWrap.classList.toggle("hidden", mode !== "custom");
  void savePatch({ evn_tariff: mode });
});

inpCustomVnd.addEventListener("change", () => {
  void savePatch({ custom_vnd_per_kwh: Number(inpCustomVnd.value) });
});

inpPsuW.addEventListener("change", () => {
  void savePatch({ psu_watts: Number(inpPsuW.value) });
});

selPsuRating.addEventListener("change", () => {
  void savePatch({ psu_rating: selPsuRating.value as PsuRating });
});

btnResetEnergy.addEventListener("click", async () => {
  const fresh = await invoke<TelemetrySnapshot>("reset_energy_stats");
  handleSnapshot(fresh);
  showToast("Đã đặt lại bộ đếm kWh hôm nay & tháng này.");
});

inpAutostart.addEventListener("change", () => {
  void savePatch({ autostart: inpAutostart.checked });
});

inpUpdateSource.addEventListener("change", () => {
  void savePatch({ update_dir: inpUpdateSource.value.trim() }).then(() =>
    refreshUpdateStatus(true)
  );
});

btnReanchor.addEventListener("click", () => {
  void invoke("reanchor_bar");
  showToast("Đã căn lại vị trí cạnh nút ^ trên Taskbar.");
});

btnExit.addEventListener("click", () => {
  void invoke("exit_app");
});

window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    if (activePane !== "main") {
      setActivePane("main");
    } else {
      void invoke("hide_flyout");
    }
  }
});

window.addEventListener("contextmenu", (e) => e.preventDefault());

async function init(): Promise<void> {
  snow = new SnowEngine(snowCanvas, config.snow_density, config.motion_mode);

  const [cfg, dark, snap] = await Promise.all([
    invoke<AppConfig>("get_config"),
    invoke<boolean>("get_theme_is_dark"),
    invoke<TelemetrySnapshot>("get_snapshot"),
  ]);
  config = cfg;
  snow.setDensity(config.snow_density);
  snow.setMotionMode(config.motion_mode);
  applyTheme(dark);
  syncSettingsUi();
  handleSnapshot(snap);
  void refreshUpdateStatus(false);

  await listen<TelemetrySnapshot>("telemetry-update", (e) => handleSnapshot(e.payload));
  await listen<AppConfig>("config-updated", (e) => {
    config = e.payload;
    snow.setDensity(config.snow_density);
    snow.setMotionMode(config.motion_mode);
    if (flyoutVisible && config.snow_density !== "off") {
      snow.start();
    }
    syncSettingsUi();
    renderMetricsText();
  });
  await listen("open-settings", () => {
    setActivePane("settings");
  });
  await listen<boolean>("theme-changed", (e) => applyTheme(e.payload));
  await listen<VisibilityPayload>("visibility-changed", (e) => {
    if (e.payload.window !== "flyout") return;
    flyoutVisible = e.payload.visible;
    if (flyoutVisible) {
      // Replay staggered card entrance smoothly on each open
      document.querySelectorAll<HTMLElement>(".gauge-card").forEach((card) => {
        card.style.animation = "none";
        void card.offsetWidth;
        card.style.animation = "";
      });
      if (config.snow_density !== "off") {
        snow.start();
      }
      void refreshUpdateStatus(false);
      if (latest) {
        const vPct =
          latest.gpu.vram_used_mb !== null && latest.gpu.vram_total_mb
            ? (latest.gpu.vram_used_mb / latest.gpu.vram_total_mb) * 100
            : 0;
        if (config.motion_mode === "eco") {
          animCpu.snap(latest.cpu.usage_pct);
          animRam.snap(latest.ram.usage_pct);
          animGpu.snap(latest.gpu.usage_pct ?? 0);
          animVram.snap(vPct);
          renderAnimatedGauges();
        } else {
          animCpu.snap(0);
          animRam.snap(0);
          animGpu.snap(0);
          animVram.snap(0);
          animCpu.setTarget(latest.cpu.usage_pct);
          animRam.setTarget(latest.ram.usage_pct);
          animGpu.setTarget(latest.gpu.usage_pct ?? 0);
          animVram.setTarget(vPct);
        }
      }
      ensureGaugeLoop();
    } else {
      if (activePane !== "main") {
        setActivePane("main");
      }
      snow.stop();
      stopGaugeLoop();
    }
  });
}

void init();
