import test from "node:test";
import assert from "node:assert/strict";
import { thermalColor, ramColor, systemHealthLabel } from "../src/thermal-color.ts";
import { SmoothValue } from "../src/animator.ts";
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

test("test_animator_and_snow_clamp_large_dt", () => {
  const sv = new SmoothValue(0, 10);
  sv.setTarget(100);
  const afterHugeGap = sv.step(10.0);
  assert.ok(afterHugeGap > 0 && afterHugeGap < 60, `unexpected jump: ${afterHugeGap}`);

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

test("test_vietnamese_health_labels", () => {
  assert.equal(systemHealthLabel(45, 39, 70, 85).text, "Hệ thống mát mẻ");
  assert.equal(systemHealthLabel(62, 55, 70, 85).text, "Nhiệt độ ổn định");
  assert.equal(systemHealthLabel(75, 68, 70, 85).text, "Đang tải cao");
  assert.equal(systemHealthLabel(88, 72, 70, 85).text, "Cảnh báo nhiệt cao");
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
