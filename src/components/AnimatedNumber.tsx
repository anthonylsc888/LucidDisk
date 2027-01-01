import { useSpring } from "framer-motion";
import { useEffect, useRef } from "react";

interface AnimatedNumberProps {
  value: number;
  format: (n: number) => string;
  className?: string;
}

/**
 * Lightweight zero-re-render spring number ticker inspired by Motion's AnimateNumber.
 * Updates `span.textContent` directly from Motion's `useSpring` subscription so
 * live disk scans stay locked at 60–120 FPS with zero React reconciliation overhead.
 */
export function AnimatedNumber({ value, format, className = "" }: AnimatedNumberProps) {
  const ref = useRef<HTMLSpanElement>(null);
  const formatRef = useRef(format);
  formatRef.current = format;

  const spring = useSpring(value, {
    stiffness: 180,
    damping: 26,
    mass: 0.5,
  });

  useEffect(() => {
    spring.set(value);
  }, [value, spring]);

  useEffect(() => {
    if (ref.current) {
      ref.current.textContent = formatRef.current(spring.get());
    }
    const unsub = spring.on("change", (latest) => {
      if (ref.current) {
        ref.current.textContent = formatRef.current(Math.max(0, latest));
      }
    });
    return unsub;
  }, [spring]);

  return (
    <span ref={ref} className={`tabular-nums ${className}`}>
      {format(value)}
    </span>
  );
}
