import { AnimatePresence, motion } from "framer-motion";
import { Check, ChevronDown } from "lucide-react";
import { useEffect, useRef, useState } from "react";

export interface SelectOption {
  value: string;
  label: string;
  sublabel?: string;
  /** Optional 0..100 usage bar rendered cleanly inside the dropdown item. */
  progress?: number;
}

interface SelectProps {
  value: string;
  options: SelectOption[];
  onChange: (value: string) => void;
  placeholder?: string;
  className?: string;
  fullWidth?: boolean;
  variant?: "default" | "ghost";
}

export function Select({
  value,
  options,
  onChange,
  placeholder = "Select...",
  className = "",
  fullWidth = false,
  variant = "default",
}: SelectProps) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onDoc = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onDoc);
    return () => document.removeEventListener("mousedown", onDoc);
  }, []);

  const current = options.find((o) => o.value === value);

  return (
    <div
      ref={ref}
      className={`relative ${fullWidth ? "w-full" : "inline-block"} ${className}`}
    >
      <motion.button
        type="button"
        whileTap={{ scale: 0.98 }}
        transition={{ duration: 0.1 }}
        onClick={() => setOpen((v) => !v)}
        className={`flex items-center justify-between gap-2 text-xs transition-colors cursor-pointer ${
          variant === "ghost"
            ? "px-2 py-1 rounded-md text-zinc-200 hover:bg-white/[0.06] font-medium"
            : "px-3 py-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.07] border border-white/10 text-zinc-100"
        } ${fullWidth ? "w-full" : variant === "ghost" ? "" : "min-w-[140px]"}`}
      >
        <span className="truncate">{current ? current.label : placeholder}</span>
        <motion.span
          animate={{ rotate: open ? 180 : 0 }}
          transition={{ type: "spring", stiffness: 460, damping: 32 }}
          className="flex items-center shrink-0"
        >
          <ChevronDown className="w-3.5 h-3.5 text-zinc-400" />
        </motion.span>
      </motion.button>

      <AnimatePresence>
        {open && (
          <motion.div
            initial={{ opacity: 0, y: -4, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -4, scale: 0.98 }}
            transition={{ duration: 0.14, ease: [0.22, 1, 0.36, 1] }}
            className="absolute z-50 left-0 mt-1.5 min-w-full w-max max-w-[320px] max-h-72 overflow-y-auto rounded-xl bg-[#141418] backdrop-blur-xl border border-white/10 shadow-2xl p-1"
          >
            {options.map((opt) => {
              const active = opt.value === value;
              const pct =
                typeof opt.progress === "number"
                  ? Math.min(100, Math.max(0, opt.progress))
                  : null;
              const barColor =
                pct !== null
                  ? pct >= 90
                    ? "bg-rose-500"
                    : pct >= 70
                    ? "bg-amber-500"
                    : "bg-emerald-500"
                  : "";
              return (
                <button
                  key={opt.value}
                  type="button"
                  onClick={() => {
                    onChange(opt.value);
                    setOpen(false);
                  }}
                  className={`w-full flex items-center justify-between gap-3 px-2.5 py-2 rounded-lg text-left text-xs transition-colors cursor-pointer ${
                    active
                      ? "bg-white/[0.1] text-white"
                      : "text-zinc-300 hover:bg-white/[0.06]"
                  }`}
                >
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="truncate font-medium">{opt.label}</div>
                    {opt.sublabel && (
                      <div className="truncate text-[11px] font-sans tabular-nums text-zinc-400">
                        {opt.sublabel}
                      </div>
                    )}
                    {pct !== null && (
                      <div
                        className="h-1 w-full rounded-full overflow-hidden"
                        style={{ backgroundColor: "var(--track-bg)" }}
                      >
                        <div
                          className={`h-full rounded-full transition-[width] duration-200 ${barColor}`}
                          style={{ width: `${Math.max(2, pct)}%` }}
                        />
                      </div>
                    )}
                  </div>
                  {active && <Check className="w-3.5 h-3.5 text-white shrink-0" />}
                </button>
              );
            })}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
