import { useRef } from "react";

interface DepthSliderProps {
  label: string;
  value: number;
  min?: number;
  max?: number;
  onChange: (value: number) => void;
}

export function DepthSlider({
  label,
  value,
  min = 2,
  max = 8,
  onChange,
}: DepthSliderProps) {
  const trackRef = useRef<HTMLDivElement>(null);
  const pct = ((value - min) / (max - min)) * 100;

  const updateFromClientX = (clientX: number) => {
    const el = trackRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const ratio = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
    const next = Math.round(min + ratio * (max - min));
    if (next !== value) onChange(next);
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    updateFromClientX(e.clientX);
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.buttons !== 1) return;
    updateFromClientX(e.clientX);
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "ArrowLeft" || e.key === "ArrowDown") {
      e.preventDefault();
      onChange(Math.max(min, value - 1));
    } else if (e.key === "ArrowRight" || e.key === "ArrowUp") {
      e.preventDefault();
      onChange(Math.min(max, value + 1));
    }
  };

  return (
    <div className="inline-flex items-center gap-2 select-none">
      <span className="text-[11px] font-normal text-zinc-500">{label}</span>

      <div
        ref={trackRef}
        role="slider"
        tabIndex={0}
        aria-label={label}
        aria-valuemin={min}
        aria-valuemax={max}
        aria-valuenow={value}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onKeyDown={handleKeyDown}
        className="relative w-20 h-4 flex items-center cursor-pointer outline-none group"
      >
        <div
          className="w-full h-[2.5px] rounded-full"
          style={{ backgroundColor: "var(--track-bg)" }}
        >
          <div
            className="h-full rounded-full transition-[width] duration-75"
            style={{ width: `${pct}%`, backgroundColor: "var(--accent)" }}
          />
        </div>

        <div
          className="absolute top-1/2 -translate-y-1/2 -translate-x-1/2 w-2.5 h-2.5 rounded-full ring-2 ring-[var(--bg-surface)] group-hover:scale-110 transition-transform duration-100 pointer-events-none"
          style={{ left: `${pct}%`, backgroundColor: "var(--accent)" }}
        />
      </div>

      <span className="w-3.5 text-[11px] font-mono font-normal text-zinc-300 text-right">
        {value}
      </span>
    </div>
  );
}
