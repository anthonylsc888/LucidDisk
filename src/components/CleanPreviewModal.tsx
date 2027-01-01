import { AnimatePresence, motion } from "framer-motion";
import { AlertTriangle, ShieldAlert, Trash2, X } from "lucide-react";
import { useState } from "react";
import { formatBytes } from "../lib/format";
import { useI18n } from "../lib/i18n";
import type { CleanActionMode, CleanPlan } from "../types";

interface CleanPreviewModalProps {
  open: boolean;
  plan: CleanPlan | null;
  busy: boolean;
  onClose: () => void;
  onConfirm: (mode: CleanActionMode) => void;
}

export function CleanPreviewModal({
  open,
  plan,
  busy,
  onClose,
  onConfirm,
}: CleanPreviewModalProps) {
  const { t } = useI18n();
  const [mode, setMode] = useState<CleanActionMode>("recycle_bin");

  return (
    <AnimatePresence>
      {open && plan && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-sm p-4"
        >
          <motion.div
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.96, y: 8 }}
            transition={{ duration: 0.16, ease: [0.22, 1, 0.36, 1] }}
            className="w-full max-w-2xl rounded-2xl bg-[#141418] border border-white/10 shadow-2xl overflow-hidden flex flex-col max-h-[80vh]"
          >
            <div className="flex items-center justify-between px-5 py-4 border-b border-white/[0.07]">
              <div>
                <h2 className="text-sm font-semibold text-white">{t("clean.title")}</h2>
                <p className="text-xs text-zinc-400 mt-0.5">{t("clean.subtitle")}</p>
              </div>
              <button
                type="button"
                onClick={onClose}
                className="p-1.5 rounded-lg text-zinc-400 hover:text-white hover:bg-white/[0.06] cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="px-5 py-3 flex items-center gap-4 text-xs border-b border-white/[0.06] bg-white/[0.02]">
              <div>
                <span className="text-zinc-500">{t("clean.allowed")}: </span>
                <span className="text-emerald-400 font-semibold">{plan.allowed_count}</span>
              </div>
              {plan.blocked_count > 0 && (
                <div>
                  <span className="text-zinc-500">{t("clean.blocked")}: </span>
                  <span className="text-rose-400 font-semibold">{plan.blocked_count}</span>
                </div>
              )}
              <div className="ml-auto">
                <span className="text-zinc-500">{t("clean.reclaimable")}: </span>
                <span className="text-white font-semibold">
                  {formatBytes(plan.total_reclaimable_bytes)}
                </span>
              </div>
            </div>

            <div className="flex-1 overflow-y-auto px-5 py-3 space-y-1.5">
              {plan.items.map((item) => (
                <div
                  key={item.path}
                  className={`flex items-center justify-between gap-3 px-3 py-2 rounded-lg text-xs border ${
                    item.blocked
                      ? "bg-rose-500/10 border-rose-500/20 text-rose-200"
                      : "bg-white/[0.03] border-white/[0.06] text-zinc-200"
                  }`}
                >
                  <div className="min-w-0 flex items-center gap-2">
                    {item.blocked ? (
                      <ShieldAlert className="w-3.5 h-3.5 text-rose-400 shrink-0" />
                    ) : (
                      <Trash2 className="w-3.5 h-3.5 text-zinc-500 shrink-0" />
                    )}
                    <div className="min-w-0">
                      <div className="truncate font-mono text-[11px]">{item.path}</div>
                      {item.reason && (
                        <div className="text-[10px] text-rose-400">{item.reason}</div>
                      )}
                    </div>
                  </div>
                  <span className="shrink-0 font-mono text-[11px] text-zinc-400">
                    {formatBytes(item.size_bytes)}
                  </span>
                </div>
              ))}
            </div>

            <div className="px-5 py-4 border-t border-white/[0.07] bg-white/[0.02] space-y-3">
              <div className="flex items-center gap-3 text-xs">
                <label className="flex items-center gap-2 cursor-pointer text-zinc-200">
                  <input
                    type="radio"
                    name="clean-mode"
                    checked={mode === "recycle_bin"}
                    onChange={() => setMode("recycle_bin")}
                  />
                  <span>{t("clean.modeRecycle")}</span>
                </label>
                <label className="flex items-center gap-2 cursor-pointer text-rose-300">
                  <input
                    type="radio"
                    name="clean-mode"
                    checked={mode === "permanent"}
                    onChange={() => setMode("permanent")}
                  />
                  <AlertTriangle className="w-3.5 h-3.5" />
                  <span>{t("clean.modePermanent")}</span>
                </label>
              </div>

              <div className="flex items-center justify-end gap-2">
                <button
                  type="button"
                  onClick={onClose}
                  className="px-3.5 py-1.5 rounded-lg text-xs text-zinc-300 hover:bg-white/[0.06] cursor-pointer"
                >
                  {t("clean.cancel")}
                </button>
                <button
                  type="button"
                  disabled={busy || plan.allowed_count === 0}
                  onClick={() => onConfirm(mode)}
                  className="px-4 py-1.5 rounded-lg text-xs font-medium bg-white text-[#0f0f12] hover:opacity-90 disabled:opacity-40 cursor-pointer"
                >
                  {t("clean.confirm")}
                </button>
              </div>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
