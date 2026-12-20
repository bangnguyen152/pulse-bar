type Rgb = [number, number, number];

function hexToRgb(hex: string): Rgb {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function rgbToHex([r, g, b]: Rgb): string {
  const toHex = (v: number) =>
    Math.max(0, Math.min(255, Math.round(v)))
      .toString(16)
      .padStart(2, "0");
  return `#${toHex(r)}${toHex(g)}${toHex(b)}`;
}

function lerpRgb(a: Rgb, b: Rgb, t: number): Rgb {
  const k = Math.max(0, Math.min(1, t));
  return [
    a[0] + (b[0] - a[0]) * k,
    a[1] + (b[1] - a[1]) * k,
    a[2] + (b[2] - a[2]) * k,
  ];
}

function interpolateStops(value: number, stops: Array<[number, string]>): string {
  if (value <= stops[0][0]) return stops[0][1].toLowerCase();
  for (let i = 1; i < stops.length; i++) {
    const [t1, c1] = stops[i - 1];
    const [t2, c2] = stops[i];
    if (value <= t2) {
      const span = Math.max(0.001, t2 - t1);
      return rgbToHex(lerpRgb(hexToRgb(c1), hexToRgb(c2), (value - t1) / span));
    }
  }
  return stops[stops.length - 1][1].toLowerCase();
}

/**
 * Continuous cold-to-hot temperature gradient:
 * <= 35°C icy blue -> 45°C teal -> 58°C fresh green -> warnTemp yellow -> midpoint orange -> >= hotTemp coral red
 */
export function thermalColor(
  tempC: number | null,
  warnTemp = 70,
  hotTemp = 85
): string {
  if (tempC === null || !Number.isFinite(tempC)) {
    return "#94a3b8";
  }
  const w = Math.max(45, Math.min(90, warnTemp));
  const h = Math.max(w + 5, Math.min(100, hotTemp));
  const midWarm = w + (h - w) * 0.55;
  // Keep stops strictly monotonic even when warnTemp is low (45..50)
  const stops: Array<[number, string]> = [[35, "#38bdf8"]];
  if (w > 46) {
    stops.push([Math.min(45, 35 + (w - 35) * 0.35), "#2dd4bf"]);
    stops.push([Math.min(58, 35 + (w - 35) * 0.72), "#4ade80"]);
  } else if (w > 40) {
    stops.push([35 + (w - 35) * 0.5, "#2dd4bf"]);
  }
  stops.push([w, "#facc15"]);
  stops.push([midWarm, "#fb923c"]);
  stops.push([h, "#f43f5e"]);
  return interpolateStops(tempC, stops);
}

export function ramColor(usagePct: number): string {
  if (!Number.isFinite(usagePct)) return "#94a3b8";
  return interpolateStops(usagePct, [
    [65, "#a78bfa"],
    [80, "#facc15"],
    [92, "#f43f5e"],
  ]);
}

export function systemHealthLabel(
  cpuTemp: number | null,
  gpuTemp: number | null,
  warnTemp = 70,
  hotTemp = 85
): { text: string; color: string } {
  const temps = [cpuTemp, gpuTemp].filter(
    (v): v is number => v !== null && Number.isFinite(v)
  );
  if (temps.length === 0) {
    return { text: "Đang theo dõi", color: "#38bdf8" };
  }
  const peak = Math.max(...temps);
  const color = thermalColor(peak, warnTemp, hotTemp);
  if (peak >= hotTemp) {
    return { text: "Cảnh báo nhiệt cao", color };
  }
  if (peak >= warnTemp) {
    return { text: "Đang tải cao", color };
  }
  if (peak >= 56) {
    return { text: "Nhiệt độ ổn định", color };
  }
  return { text: "Hệ thống mát mẻ", color };
}
