import { useEffect, useMemo, useRef, useState } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import { Button } from "@/components/Button";
import { formatValue } from "@/lib/format";
import type { Series } from "@/types";

const COLORS = [
  "#6366f1", "#10b981", "#f59e0b", "#ef4444", "#06b6d4", "#a855f7", "#84cc16", "#ec4899",
  "#f97316", "#14b8a6", "#3b82f6", "#eab308", "#d946ef", "#22c55e", "#f43f5e", "#0ea5e9",
];
const HEIGHT = 200;

/** Steps of the value axis for bytes, so the marks fall on 128 MiB, 256 MiB, 1 GiB and not on 191 MiB. */
const BYTE_STEPS = [1, 1024, 1024 ** 2, 1024 ** 3, 1024 ** 4].flatMap((unit) =>
  [1, 2, 4, 8, 16, 32, 64, 128, 256, 512].map((step) => step * unit),
);

interface Props {
  series: Series[];
  unit?: string | null;
  /** The label that names a line. */
  legend?: string | null;
}

function nameOf(series: Series, legend?: string | null): string {
  if (legend && series.labels[legend]) return series.labels[legend];
  const labels = Object.entries(series.labels).filter(([key]) => key !== "__name__");
  return labels.length === 0 ? "value" : labels.map(([key, value]) => `${key}=${value}`).join(" ");
}

function peak(series: Series): number {
  return series.points.reduce((max, [, value]) => Math.max(max, value), 0);
}

/** Lines over time. Series may have different timestamps, so they are aligned on one axis. */
export function Chart({ series, unit, legend }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const plotRef = useRef<uPlot | null>(null);
  /** Names of the lines turned off under the chart. */
  const [off, setOff] = useState<Set<string>>(new Set());
  /** Index of the time under the pointer; null = show the newest value. */
  const [at, setAt] = useState<number | null>(null);

  const { names, data } = useMemo(() => {
    // The largest lines come first and get the first colours.
    const shown = [...series].sort((a, b) => peak(b) - peak(a));
    const measured = [...new Set(shown.flatMap((s) => s.points.map(([t]) => t)))].sort((a, b) => a - b);
    // A stretch with no measurements (the monitoring was off) gets one empty time, so the line breaks
    // there and is not drawn straight across it.
    const step = measured.slice(1).reduce((min, t, i) => Math.min(min, t - measured[i]), Infinity);
    const times = measured.flatMap((t, i) => (i > 0 && t - measured[i - 1] > step * 2 ? [measured[i - 1] + step, t] : [t]));
    const values = shown.map((s) => {
      const byTime = new Map(s.points);
      return times.map((t) => byTime.get(t) ?? null);
    });
    return { names: shown.map((s) => nameOf(s, legend)), data: [times, ...values] as uPlot.AlignedData };
  }, [series, legend]);

  useEffect(() => {
    if (!box.current || names.length === 0) return;
    const dark = document.documentElement.classList.contains("dark");
    const axis = {
      stroke: dark ? "#9ca3af" : "#4b5563",
      font: "11px system-ui",
      grid: { stroke: dark ? "rgba(255,255,255,0.06)" : "rgba(0,0,0,0.06)", width: 1 },
      ticks: { show: false },
    };
    const plot = new uPlot(
      {
        width: box.current.clientWidth,
        height: HEIGHT,
        padding: [8, 8, 0, 0],
        series: [{}, ...names.map((_, index) => ({ stroke: COLORS[index % COLORS.length], width: 1.5, points: { show: false } }))],
        scales: {
          // From zero, so a small change does not look like a cliff; a percentage is always shown of 100.
          y: { range: (_: uPlot, _min: number, max: number) => [0, unit === "percent" ? Math.max(100, max) : max > 0 ? max * 1.1 : 1] },
        },
        axes: [
          axis,
          {
            ...axis,
            size: 64,
            ...(unit === "bytes" ? { incrs: BYTE_STEPS } : {}),
            values: (_: uPlot, ticks: number[]) => ticks.map((tick) => formatValue(tick, unit)),
          },
        ],
        legend: { show: false },
        // Pointing at a name under the chart fades every other line.
        focus: { alpha: 0.12 },
        hooks: { setCursor: [(u: uPlot) => setAt(u.cursor.idx ?? null)] },
      },
      data,
      box.current,
    );
    plotRef.current = plot;
    const observer = new ResizeObserver(() => {
      if (box.current) plot.setSize({ width: box.current.clientWidth, height: HEIGHT });
    });
    observer.observe(box.current);
    return () => {
      observer.disconnect();
      plot.destroy();
      plotRef.current = null;
    };
  }, [names, data, unit]);

  useEffect(() => {
    names.forEach((name, line) => plotRef.current?.setSeries(line + 1, { show: !off.has(name) }));
  }, [names, off]);

  function toggle(name: string) {
    setOff((current) => {
      const next = new Set(current);
      if (!next.delete(name)) next.add(name);
      return next;
    });
  }

  if (series.length === 0) {
    return <p className="text-sm text-gray-500 dark:text-gray-400 py-8 text-center">No data in this period.</p>;
  }

  const times = data[0];
  const index = at ?? times.length - 1;
  return (
    <div>
      <div ref={box} />
      <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs" onMouseLeave={() => plotRef.current?.setSeries(null, { focus: false })}>
        {names.map((name, line) => {
          const value = data[line + 1][index];
          const shown = !off.has(name);
          const color = COLORS[line % COLORS.length];
          return (
            <Button
              key={`${name}-${line}`}
              variant="plain"
              aria-pressed={shown}
              title={shown ? "Hide this line" : "Show this line"}
              onClick={() => toggle(name)}
              onMouseEnter={() => shown && plotRef.current?.setSeries(line + 1, { focus: true })}
              className={`flex items-center gap-1.5 ${shown ? "text-gray-700 dark:text-gray-200" : "text-gray-400 dark:text-gray-500 line-through"}`}
            >
              <span className="w-2.5 h-2.5 rounded-sm shrink-0 border" style={{ borderColor: color, background: shown ? color : "transparent" }} />
              <span>{name}</span>
              {shown && <span className="font-mono font-normal text-gray-500 dark:text-gray-400">{value == null ? "–" : formatValue(value, unit)}</span>}
            </Button>
          );
        })}
        {names.length > 1 && (
          <>
            <Button size="sm" variant="secondary" className="!px-2 !py-0.5" onClick={() => setOff(new Set())}>
              All
            </Button>
            <Button size="sm" variant="secondary" className="!px-2 !py-0.5" onClick={() => setOff(new Set(names))}>
              None
            </Button>
          </>
        )}
      </div>
      <p className="mt-1 text-xs text-gray-500 dark:text-gray-400">
        {at == null ? "Newest values" : new Date(times[index] * 1000).toLocaleString()}
      </p>
    </div>
  );
}
