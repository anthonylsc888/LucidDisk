import { invoke } from "@tauri-apps/api/core";
import { AnimatePresence, motion } from "framer-motion";
import { ArrowRight, Download, Loader2, X } from "lucide-react";
import { useEffect, useState } from "react";
import { useI18n } from "../lib/i18n";
import { LucidLogo } from "./LucidLogo";

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string | null;
  update_available: boolean;
  release_url: string | null;
  asset_url: string | null;
  asset_name: string | null;
  sha256_url?: string | null;
  notes: string | null;
}

interface UpdateModalProps {
  open: boolean;
  info: UpdateCheckResult | null;
  onClose: () => void;
}

export function UpdateModal({ open, info, onClose }: UpdateModalProps) {
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) {
      setBusy(false);
      setError(null);
    }
  }, [open]);

  const handleUpdate = async () => {
    if (!info) return;
    if (!info.asset_url || !info.asset_name) {
      if (info.release_url) {
        void invoke("open_external_url", { url: info.release_url }).catch(() => {});
        onClose();
      } else {
        setError(t("update.noAsset"));
      }
      return;
    }

    setBusy(true);
    setError(null);
    try {
      await invoke("download_and_install_update", {
        url: info.asset_url,
        fileName: info.asset_name,
        sha256Url: info.sha256_url ?? null,
      });
    } catch (err) {
      setBusy(false);
      setError(String(err));
    }
  };

  return (
    <AnimatePresence>
      {open && info && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          className="fixed inset-0 z-50 bg-black/50 backdrop-blur-xs flex items-center justify-center p-4"
          onClick={() => !busy && onClose()}
        >
          <motion.div
            initial={{ opacity: 0, y: 10, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 6, scale: 0.98 }}
            transition={{ duration: 0.16, ease: "easeOut" }}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl bg-[#141418] border border-white/[0.09] shadow-2xl overflow-hidden flex flex-col"
          >
            <div className="h-11 px-4 flex items-center justify-between bg-[#111115]">
              <div className="flex items-center gap-2">
                <LucidLogo className="w-4 h-4" />
                <span className="text-[13px] font-semibold text-white">
                  {t("update.title")}
                </span>
              </div>
              {!busy && (
                <button
                  type="button"
                  onClick={onClose}
                  className="p-1.5 rounded-full hover:bg-white/10 text-zinc-400 hover:text-white transition-colors cursor-pointer"
                >
                  <X className="w-4 h-4" />
                </button>
              )}
            </div>

            <div className="p-5 space-y-4">
              <div className="flex items-center gap-2 text-xs text-zinc-400">
                <span className="px-2 py-0.5 rounded-md bg-white/[0.05] text-zinc-300 tabular-nums">
                  v{info.current_version}
                </span>
                <ArrowRight className="w-3.5 h-3.5 text-zinc-600" />
                <span className="px-2 py-0.5 rounded-md bg-white text-[#0f0f12] font-semibold tabular-nums">
                  v{info.latest_version ?? "?"}
                </span>
              </div>

              {info.notes && (
                <div className="rounded-xl bg-white/[0.03] border border-white/[0.06] px-3.5 py-3 text-xs text-zinc-300 leading-relaxed whitespace-pre-wrap max-h-40 overflow-y-auto">
                  {info.notes
                    .replace(/\*\*(.*?)\*\*/g, "$1")
                    .replace(/`([^`]+)`/g, "$1")
                    .replace(/^#{1,3}\s+/gm, "")}
                </div>
              )}

              {error && (
                <div className="rounded-lg bg-rose-500/10 border border-rose-500/20 px-3 py-2 text-xs text-rose-300">
                  {error}
                </div>
              )}

              <div className="flex items-center justify-end gap-2 pt-1">
                {!busy && (
                  <button
                    type="button"
                    onClick={onClose}
                    className="px-3 py-1.5 rounded-lg text-xs text-zinc-400 hover:text-white hover:bg-white/[0.06] cursor-pointer"
                  >
                    {t("update.later")}
                  </button>
                )}
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleUpdate()}
                  className="flex items-center gap-1.5 px-4 py-1.5 rounded-lg bg-white text-[#0f0f12] text-xs font-semibold hover:opacity-90 disabled:opacity-50 cursor-pointer"
                >
                  {busy ? (
                    <>
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      {t("update.downloading")}
                    </>
                  ) : (
                    <>
                      <Download className="w-3.5 h-3.5" />
                      {t("update.install")}
                    </>
                  )}
                </button>
              </div>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
