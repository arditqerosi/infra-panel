import { useId, useLayoutEffect, useRef } from "react";

const DURATION_MS = 620;

interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

const boxOf = ({ offsetLeft, offsetTop, offsetWidth, offsetHeight }: HTMLElement): Box => ({
  left: offsetLeft,
  top: offsetTop,
  width: offsetWidth,
  height: offsetHeight,
});

const css = ({ left, top, width, height }: Box) => ({ left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` });

/** A drop inside `box`, `size` wide and high, at its left (0) to right (1) end. */
function drop({ left, top, width, height }: Box, size: number, end: number): Box {
  return { left: left + (width - size) * end, top: top + (height - size) / 2, width: size, height: size };
}

/** `box` wider and lower by `by`, around the same middle. */
function squash({ left, top, width, height }: Box, by: number): Box {
  return { left: left - by, top: top + by / 2, width: width + 2 * by, height: height - by };
}

/** The old pill drains into a drop, the drop crosses over, and the new pill fills from it. */
function flow(old: HTMLElement, bubble: HTMLElement, pill: HTMLElement, from: Box, to: Box): Animation[] {
  const right = to.left >= from.left;
  const leaves = right ? 1 : 0;
  const arrives = right ? 0 : 1;
  const size = Math.min(from.height, to.height) * 0.72;
  const start = drop(from, size, leaves);
  const end = drop(to, size, arrives);
  // Still held by the old pill, and already on its way.
  const reach = Math.min(size, Math.abs(end.left - start.left));
  const stretched: Box = { left: right ? start.left : start.left - reach, top: start.top + size * 0.08, width: size + reach, height: size * 0.84 };
  const middle: Box = {
    left: (start.left + end.left) / 2 - size * 0.3,
    top: (start.top + end.top) / 2 + size * 0.1,
    width: size * 1.6,
    height: size * 0.8,
  };
  const options: KeyframeAnimationOptions = { duration: DURATION_MS, fill: "both" };
  return [
    old.animate(
      [
        { ...css(from), easing: "ease-in" },
        { ...css(drop(from, size, leaves)), offset: 0.32, easing: "ease-in" },
        { ...css(drop(from, 0, leaves)), offset: 0.5 },
        { ...css(drop(from, 0, leaves)) },
      ],
      options,
    ),
    bubble.animate(
      [
        { ...css(start), offset: 0 },
        { ...css(start), offset: 0.1, easing: "ease-in" },
        { ...css(stretched), offset: 0.3 },
        { ...css(middle), offset: 0.46, easing: "ease-out" },
        { ...css(end), offset: 0.62 },
        { ...css(end) },
      ],
      options,
    ),
    pill.animate(
      [
        { ...css(drop(to, 0, arrives)), offset: 0 },
        { ...css(drop(to, 0, arrives)), offset: 0.54, easing: "ease-out" },
        { ...css(squash(to, 3)), offset: 0.82, easing: "ease-in-out" },
        { ...css(squash(to, -1)), offset: 0.92, easing: "ease-in-out" },
        { ...css(to) },
      ],
      options,
    ),
  ];
}

/**
 * The colour behind the pressed button of its parent, which must be positioned. It flows like water
 * to the next one: while it moves, a filter melts shapes that are close to each other into one.
 */
export function LiquidPill({ value }: { value: string }) {
  const filter = `liquid${useId().replace(/\W/g, "")}`;
  const layer = useRef<HTMLDivElement>(null);
  const old = useRef<HTMLDivElement>(null);
  const bubble = useRef<HTMLDivElement>(null);
  const pill = useRef<HTMLDivElement>(null);
  const last = useRef<{ value: string; box: Box } | null>(null);

  useLayoutEffect(() => {
    const target = layer.current?.parentElement?.querySelector<HTMLElement>(':scope > [aria-pressed="true"]');
    if (!layer.current || !old.current || !bubble.current || !pill.current || !target) return;
    const [area, oldPill, drops, newPill] = [layer.current, old.current, bubble.current, pill.current];

    let running: Animation[] = [];
    const rest = () => {
      running.forEach((animation) => animation.cancel());
      running = [];
      area.style.filter = "";
      oldPill.hidden = true;
      drops.hidden = true;
    };
    const place = () => {
      const box = boxOf(target);
      Object.assign(newPill.style, css(box));
      last.current = { value, box };
    };

    const from = last.current;
    place();
    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (from && from.value !== value && from.box.width > 0 && target.offsetWidth > 0 && !still) {
      area.style.filter = `url(#${filter})`;
      oldPill.hidden = false;
      drops.hidden = false;
      running = flow(oldPill, drops, newPill, from.box, boxOf(target));
      // Rejects when it is cancelled, and then `rest` ran already.
      running[0].finished.then(rest, () => {});
    }

    // The window got narrower, a font arrived, or a hidden view was opened.
    const observer = new ResizeObserver(() => {
      const { left, top, width, height } = boxOf(target);
      const box = last.current?.box;
      if (box && box.left === left && box.top === top && box.width === width && box.height === height) return;
      rest();
      place();
    });
    observer.observe(target);
    if (area.parentElement) observer.observe(area.parentElement);
    return () => {
      observer.disconnect();
      rest();
    };
  }, [value, filter]);

  return (
    <>
      <svg aria-hidden="true" className="absolute h-0 w-0">
        <filter id={filter} x="-10%" y="-50%" width="120%" height="200%" colorInterpolationFilters="sRGB">
          <feGaussianBlur stdDeviation="6" />
          {/* Makes the blurred edge hard again: what touched in the blur is now one shape. */}
          <feColorMatrix values="1 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 20 -9" />
        </filter>
      </svg>
      <div ref={layer} aria-hidden="true" className="pointer-events-none absolute inset-0">
        <div ref={old} hidden className="absolute rounded-full bg-accent" />
        <div ref={bubble} hidden className="absolute rounded-full bg-accent" />
        <div ref={pill} className="absolute rounded-full bg-accent" />
      </div>
    </>
  );
}
