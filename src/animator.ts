export const MAX_DT_SEC = 0.05;

export class SmoothValue {
  private current: number;
  private target: number;
  private speed: number;

  constructor(initial = 0, speed = 10) {
    this.current = Number.isFinite(initial) ? initial : 0;
    this.target = this.current;
    this.speed = Math.max(1, speed);
  }

  setTarget(target: number): void {
    if (Number.isFinite(target)) {
      this.target = target;
    }
  }

  snap(value: number): void {
    if (Number.isFinite(value)) {
      this.current = value;
      this.target = value;
    }
  }

  step(dtSec: number): number {
    const dt = Number.isFinite(dtSec)
      ? Math.max(0, Math.min(MAX_DT_SEC, dtSec))
      : 0;
    const alpha = 1 - Math.exp(-this.speed * dt);
    this.current += (this.target - this.current) * alpha;
    if (Math.abs(this.target - this.current) < 0.04) {
      this.current = this.target;
    }
    return this.current;
  }

  get value(): number {
    return this.current;
  }

  isSettled(): boolean {
    return Math.abs(this.target - this.current) < 0.04;
  }
}
