import test from "node:test";
import assert from "node:assert/strict";
import { thermalColor, ramColor } from "../src/thermal-color.ts";
import {
  daysOfMonth,
  heatLevel,
  kwh,
  num,
  powerShares,
  sparkPoints,
  summary,
  vnd,
} from "../src/format.ts";
import { DEFAULT_CONFIG } from "../src/types.ts";
import type { TelemetrySnapshot } from "../src/types.ts";
import { stepFlake, SnowEngine } from "../src/snow.ts";

test("test_thermal_color_clamps_and_handles_nan", () => {
  assert.equal(thermalColor(null), "#94a3b8");
  assert.equal(thermalColor(Number.NaN), "#94a3b8");
  assert.equal(thermalColor(20), "#38bdf8");
  assert.equal(thermalColor(110), "#f43f5e");
  const warm = thermalColor(72, 70, 85);
  assert.match(warm, /^#[0-9a-f]{6}$/);
  assert.notEqual(warm, "#38bdf8");
  assert.notEqual(warm, "#f43f5e");
  assert.equal(ramColor(40), "#a78bfa");
  assert.equal(ramColor(95), "#f43f5e");
});

test("test_snow_clamps_large_dt", () => {
  const flake = {
    x: 50,
    y: 10,
    r: 2,
    vy: 40,
    vx: 5,
    phase: 0,
    alpha: 0.6,
    layer: 1 as const,
  };
  stepFlake(flake, 10.0, 356, 436);
  assert.ok(flake.y >= 10 && flake.y < 16, `flake teleported: ${flake.y}`);
});

function snapshot(cpu: number | null, gpu: number | null, ram = 50): TelemetrySnapshot {
  return { cpu: { temp_c: cpu }, gpu: { temp_c: gpu }, ram: { usage_pct: ram } } as TelemetrySnapshot;
}

test("summary names the part that needs attention", () => {
  const text = (...a: Parameters<typeof snapshot>) => summary(snapshot(...a), DEFAULT_CONFIG).text;
  assert.equal(text(45, 39), "Máy đang mát");
  assert.equal(text(75, 60), "CPU đang nóng lên");
  assert.equal(text(75, 88), "GPU đang quá nóng");
  assert.equal(text(90, 88), "CPU và GPU đang quá nóng");
  assert.equal(text(45, 39, 95), "RAM sắp đầy");
  assert.equal(text(null, null), "Đang theo dõi");
});

test("heat levels start exactly at the thresholds", () => {
  assert.equal(heatLevel(69.9, 70, 85), "normal");
  assert.equal(heatLevel(70, 70, 85), "warm");
  assert.equal(heatLevel(85, 70, 85), "hot");
  assert.equal(heatLevel(null, 70, 85), "normal");
});

test("numbers use Vietnamese separators", () => {
  assert.equal(num(1234.5, 1), "1.234,5");
  assert.equal(vnd(31255.4), "31.255 đ");
  assert.equal(kwh(0.456), "0,46 kWh");
});

test("sparkline ends at the right edge and stays inside", () => {
  const pts = sparkPoints([0, 100, 250, Number.NaN], 60, 92, 40).split(" ").map((p) => p.split(",").map(Number));
  assert.equal(pts.at(-1)![0], 92);
  assert.ok(pts.every(([x, y]) => x >= 0 && x <= 92 && y >= 0 && y <= 40));
  assert.equal(sparkPoints([], 60, 92, 40), "");
});

test("power shares add up to the wall power", () => {
  const p = { cpu_w: 40, gpu_w: 60, base_w: 28, dram_w: 4, dc_total_w: 132, wall_w: 150 };
  const shares = powerShares(p as TelemetrySnapshot["power"]);
  assert.equal(shares.reduce((a, s) => a + s.watts, 0), 150);
  assert.ok(Math.abs(shares.reduce((a, s) => a + s.pct, 0) - 100) < 1e-9);
});

test("history can be limited to one month", () => {
  const day = (key: string) => ({ key, label: key, kwh: 1, vnd: 1 });
  const days = [day("2026-12-24"), day("2026-11-30")];
  assert.equal(daysOfMonth(days, "2026-12").length, 1);
  assert.equal(daysOfMonth(days, "all").length, 2);
});

test("test_thermal_color_low_warn_temp_stays_monotonic", () => {
  // Review I8: warnTemp = 45 must render yellow #facc15 at 45°C, not teal
  assert.equal(thermalColor(45, 45, 55), "#facc15");
  assert.equal(thermalColor(55, 45, 55), "#f43f5e");
  assert.equal(thermalColor(35, 45, 55), "#38bdf8");
});

test("test_snow_set_density_does_not_autostart_when_stopped", () => {
  // Review C1: setDensity while hidden must NOT call requestAnimationFrame
  let rafCalls = 0;
  const origRaf = globalThis.requestAnimationFrame;
  const origWin = globalThis.window;
  (globalThis as Record<string, unknown>).requestAnimationFrame = () => {
    rafCalls++;
    return 1;
  };
  (globalThis as Record<string, unknown>).window = { devicePixelRatio: 1 };
  try {
    const fakeCanvas = {
      width: 0,
      height: 0,
      getContext: () => ({
        setTransform: () => {},
        clearRect: () => {},
      }),
      getBoundingClientRect: () => ({ width: 356, height: 436 }),
    } as unknown as HTMLCanvasElement;
    const engine = new SnowEngine(fakeCanvas, "normal", "monitor_fps");
    engine.setDensity("heavy");
    assert.equal(rafCalls, 0, "setDensity must not start rAF while engine is stopped");
  } finally {
    globalThis.requestAnimationFrame = origRaf;
    globalThis.window = origWin;
  }
});
