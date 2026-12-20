import { MAX_DT_SEC } from "./animator.ts";
import type { MotionMode, SnowDensity } from "./types.ts";

export interface Snowflake {
  x: number;
  y: number;
  r: number;
  vy: number;
  vx: number;
  phase: number;
  alpha: number;
  layer: 0 | 1 | 2;
}

const DENSITY_COUNTS: Record<SnowDensity, number> = {
  off: 0,
  light: 24,
  normal: 48,
  heavy: 84,
};

function spawnFlake(width: number, height: number, randomY: boolean): Snowflake {
  const roll = Math.random();
  const layer: 0 | 1 | 2 = roll < 0.48 ? 0 : roll < 0.84 ? 1 : 2;
  if (layer === 0) {
    // Distant fine snow
    return {
      x: Math.random() * width,
      y: randomY ? Math.random() * height : -6,
      r: 0.9 + Math.random() * 0.9,
      vy: 14 + Math.random() * 12,
      vx: -4 + Math.random() * 8,
      phase: Math.random() * Math.PI * 2,
      alpha: 0.22 + Math.random() * 0.22,
      layer,
    };
  }
  if (layer === 1) {
    // Mid-depth sparkling snow
    return {
      x: Math.random() * width,
      y: randomY ? Math.random() * height : -8,
      r: 1.6 + Math.random() * 1.3,
      vy: 26 + Math.random() * 18,
      vx: -6 + Math.random() * 14,
      phase: Math.random() * Math.PI * 2,
      alpha: 0.42 + Math.random() * 0.3,
      layer,
    };
  }
  // Near soft bokeh snow
  return {
    x: Math.random() * width,
    y: randomY ? Math.random() * height : -12,
    r: 3.0 + Math.random() * 2.2,
    vy: 38 + Math.random() * 20,
    vx: -8 + Math.random() * 18,
    phase: Math.random() * Math.PI * 2,
    alpha: 0.16 + Math.random() * 0.16,
    layer,
  };
}

export function stepFlake(
  flake: Snowflake,
  dtSec: number,
  width: number,
  height: number
): void {
  const dt = Number.isFinite(dtSec)
    ? Math.max(0, Math.min(MAX_DT_SEC, dtSec))
    : 0;
  flake.phase += dt * (0.9 + flake.layer * 0.35);
  const sway = Math.sin(flake.phase) * (8 + flake.layer * 6);
  flake.x += (flake.vx + sway) * dt;
  flake.y += flake.vy * dt;

  if (flake.y > height + flake.r * 2 + 4) {
    flake.y = -flake.r * 2 - 2;
    flake.x = Math.random() * width;
  }
  if (flake.x < -12) flake.x = width + 10;
  if (flake.x > width + 12) flake.x = -10;
}

export class SnowEngine {
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D | null;
  private flakes: Snowflake[] = [];
  private density: SnowDensity;
  private motionMode: MotionMode;
  private isDark = true;
  private rafId: number | null = null;
  private lastTs = 0;
  private ecoAccum = 0;
  private width = 356;
  private height = 436;

  constructor(
    canvas: HTMLCanvasElement,
    density: SnowDensity = "normal",
    motionMode: MotionMode = "monitor_fps"
  ) {
    this.canvas = canvas;
    this.ctx = canvas.getContext("2d");
    this.density = density;
    this.motionMode = motionMode;
    this.resize();
    this.rebuildFlakes();
  }

  resize(): void {
    const rect = this.canvas.getBoundingClientRect();
    const dpr = Math.max(1, Math.min(3, window.devicePixelRatio || 1));
    this.width = Math.max(120, Math.round(rect.width || 356));
    this.height = Math.max(120, Math.round(rect.height || 436));
    this.canvas.width = Math.round(this.width * dpr);
    this.canvas.height = Math.round(this.height * dpr);
    if (this.ctx) {
      this.ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    }
  }

  private rebuildFlakes(): void {
    const target = DENSITY_COUNTS[this.density] ?? 48;
    while (this.flakes.length < target) {
      this.flakes.push(spawnFlake(this.width, this.height, true));
    }
    if (this.flakes.length > target) {
      this.flakes.length = target;
    }
  }

  setDensity(density: SnowDensity): void {
    this.density = density;
    this.rebuildFlakes();
    if (density === "off") {
      this.clear();
      this.stop();
    }
  }

  setMotionMode(mode: MotionMode): void {
    this.motionMode = mode;
  }

  setDarkTheme(isDark: boolean): void {
    this.isDark = isDark;
  }

  clear(): void {
    if (this.ctx) {
      this.ctx.clearRect(0, 0, this.width, this.height);
    }
  }

  start(): void {
    if (this.density === "off" || this.rafId !== null) return;
    this.resize();
    this.lastTs = performance.now();
    this.ecoAccum = 0;
    const loop = (ts: number) => {
      const rawDt = (ts - this.lastTs) / 1000;
      this.lastTs = ts;

      if (this.motionMode === "eco") {
        this.ecoAccum += rawDt;
        if (this.ecoAccum < 1 / 30) {
          this.rafId = requestAnimationFrame(loop);
          return;
        }
        this.renderFrame(this.ecoAccum);
        this.ecoAccum = 0;
      } else {
        this.renderFrame(rawDt);
      }

      this.rafId = requestAnimationFrame(loop);
    };
    this.rafId = requestAnimationFrame(loop);
  }

  stop(): void {
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
  }

  private renderFrame(dtSec: number): void {
    const ctx = this.ctx;
    if (!ctx) return;
    ctx.clearRect(0, 0, this.width, this.height);

    const rgb = this.isDark ? "226, 240, 255" : "56, 128, 210";
    for (const f of this.flakes) {
      stepFlake(f, dtSec, this.width, this.height);
      const twinkle = 0.8 + 0.2 * Math.sin(f.phase * 1.9);
      const alpha = f.alpha * twinkle;

      if (f.layer === 2) {
        // Soft radial bokeh glow for near snowflakes
        const grad = ctx.createRadialGradient(f.x, f.y, 0, f.x, f.y, f.r * 1.6);
        grad.addColorStop(0, `rgba(${rgb}, ${alpha.toFixed(3)})`);
        grad.addColorStop(0.55, `rgba(${rgb}, ${(alpha * 0.45).toFixed(3)})`);
        grad.addColorStop(1, `rgba(${rgb}, 0)`);
        ctx.fillStyle = grad;
        ctx.beginPath();
        ctx.arc(f.x, f.y, f.r * 1.6, 0, Math.PI * 2);
        ctx.fill();
      } else {
        ctx.fillStyle = `rgba(${rgb}, ${alpha.toFixed(3)})`;
        ctx.beginPath();
        ctx.arc(f.x, f.y, f.r, 0, Math.PI * 2);
        ctx.fill();
      }
    }
  }
}
