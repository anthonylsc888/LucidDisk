import { invoke } from "@tauri-apps/api/core";
import { AnimatePresence, motion } from "framer-motion";
import {
  ChevronRight,
  Copy,
  FolderOpen,
  Ghost,
  History,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Trash2,
} from "lucide-react";
import { useEffect, useState } from "react";
import { formatBytes, formatDate, formatDuration, formatNumber } from "../lib/format";
import { LOCALES, useI18n, type LocaleId } from "../lib/i18n";
import { THEMES, type ThemeId } from "../lib/theme";
import type {
  CleanHistoryItem,
  DevCacheItem,
  DuplicateReport,
  GhostBreakdown,
} from "../types";
import { Select } from "./Select";
import { FileIcon, prefetchShellIcons } from "./FileIcon";

/* ─────────────────────────── Duplicates View ─────────────────────────── */

export function DuplicatesView({
  hasScan,
  onRequestClean,
}: {
  hasScan: boolean;
  onRequestClean: (paths: string[]) => void;
}) {
  const { t } = useI18n();
  const [minSize, setMinSize] = useState("1048576");
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<DuplicateReport | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());

  const runScan = async () => {
    setBusy(true);
    setSelected(new Set());
    try {
      const res = await invoke<DuplicateReport>("scan_duplicates", {
        minSizeBytes: Number(minSize),
      });
      setReport(res);
    } finally {
      setBusy(false);
    }
  };

  const toggle = (path: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  return (
    <div className="h-full flex flex-col bg-[#0f0f12] overflow-hidden">
      {!report && (
        <div className="h-full flex flex-col items-center justify-center gap-3 p-6 text-center">
          <Copy className="w-6 h-6 text-zinc-600" />
          <div className="text-xs text-zinc-500 max-w-xs">{t("dup.subtitle")}</div>
          <div className="flex items-center gap-2 mt-1">
            <Select
              variant="ghost"
              value={minSize}
              onChange={setMinSize}
              options={[
                { value: "65536", label: "≥ 64 KB" },
                { value: "1048576", label: "≥ 1 MB" },
                { value: "10485760", label: "≥ 10 MB" },
                { value: "104857600", label: "≥ 100 MB" },
              ]}
            />
            <button
              type="button"
              disabled={!hasScan || busy}
              onClick={() => void runScan()}
              className="flex items-center gap-1.5 px-4 py-1.5 rounded-lg bg-white text-[#0f0f12] text-xs font-semibold hover:opacity-90 disabled:opacity-40 cursor-pointer"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${busy ? "animate-spin" : ""}`} />
              {t("dup.scanBtn")}
            </button>
          </div>
        </div>
      )}

      {report && (
        <>
          <div className="h-9 shrink-0 flex items-center justify-between px-4 border-b border-white/[0.06] text-[11.5px] text-zinc-400 font-sans tabular-nums">
            <div className="flex items-center gap-2">
              <span className="text-zinc-200 font-medium">{formatBytes(report.total_reclaimable_bytes)}</span>
              <span className="text-zinc-600">·</span>
              <span>{formatNumber(report.groups.length)} {t("dup.groups").toLowerCase()}</span>
              <span className="text-zinc-600">·</span>
              <span>{formatDuration(report.duration_ms)}</span>
            </div>
            <div className="flex items-center gap-2">
              {selected.size > 0 && (
                <button
                  type="button"
                  onClick={() => onRequestClean(Array.from(selected))}
                  className="flex items-center gap-1 px-2 py-0.5 rounded-md bg-white text-[#0f0f12] text-[10.5px] font-medium hover:opacity-90 cursor-pointer"
                >
                  <Trash2 className="w-3 h-3" />
                  {t("dup.cleanSelected")} ({selected.size})
                </button>
              )}
              <button
                type="button"
                disabled={busy}
                onClick={() => void runScan()}
                title={t("dup.scanBtn")}
                className="w-6 h-6 flex items-center justify-center rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] cursor-pointer"
              >
                <RefreshCw className={`w-3 h-3 ${busy ? "animate-spin" : ""}`} />
              </button>
            </div>
          </div>

          <div className="flex-1 overflow-y-auto divide-y divide-white/[0.06]">
            {report.groups.map((g) => (
              <div key={g.hash_hex} className="py-1">
                <div className="px-4 py-1 flex items-center justify-between text-[11px] text-zinc-500 font-sans tabular-nums">
                  <span>{formatBytes(g.size_bytes)} × {g.paths.length}</span>
                  <span className="text-amber-400 font-medium">-{formatBytes(g.reclaimable_bytes)}</span>
                </div>
                {g.paths.map((p, idx) => (
                  <label
                    key={p}
                    className="flex items-center justify-between gap-3 px-4 h-8 text-[12px] font-sans hover:bg-white/[0.04] cursor-pointer"
                  >
                    <div className="flex items-center gap-2.5 min-w-0">
                      <input
                        type="checkbox"
                        checked={selected.has(p)}
                        onChange={() => toggle(p)}
                        className="accent-white cursor-pointer"
                      />
                      <span className="truncate text-zinc-200">{p}</span>
                      {idx === 0 && (
                        <span className="px-1.5 py-0.5 rounded text-[10px] bg-emerald-500/10 text-emerald-400 shrink-0">
                          original
                        </span>
                      )}
                    </div>
                    <button
                      type="button"
                      onClick={(e) => {
                        e.preventDefault();
                        void invoke("open_in_explorer", { path: p });
                      }}
                      className="p-1 rounded text-zinc-500 hover:text-white hover:bg-white/[0.06] cursor-pointer shrink-0"
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                    </button>
                  </label>
                ))}
              </div>
            ))}
          </div>
        </>
      )}
    </div>
  );
}

/* ─────────────────────────── Dev Caches View ─────────────────────────── */

export function DevCachesView({
  hasScan,
  onRequestClean,
}: {
  hasScan: boolean;
  onRequestClean: (paths: string[]) => void;
}) {
  const { t } = useI18n();
  const [items, setItems] = useState<DevCacheItem[]>([]);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [icons, setIcons] = useState<Map<string, string>>(() => new Map());

  const load = async () => {
    if (!hasScan) return;
    setBusy(true);
    setSelected(new Set());
    try {
      const res = await invoke<DevCacheItem[]>("scan_dev_caches", {
        minBytes: 10 * 1024 * 1024,
        staleDays: 90,
      });
      setItems(res);
      if (res.length > 0) {
        void prefetchShellIcons(res.map((r) => ({ name: r.name, is_dir: true }))).then(setIcons);
      }
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    void load();
  }, [hasScan]);

  const toggle = (path: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const toggleAll = () => {
    if (selected.size === items.length) {
      setSelected(new Set());
    } else {
      setSelected(new Set(items.map((i) => i.path)));
    }
  };

  const totalSelectedBytes = items
    .filter((i) => selected.has(i.path))
    .reduce((acc, i) => acc + i.allocated_bytes, 0);

  const badgeClass = (safety: DevCacheItem["safety"]) =>
    safety === "safe"
      ? "bg-emerald-500/10 text-emerald-400"
      : safety === "rebuildable"
      ? "bg-sky-500/10 text-sky-400"
      : "bg-amber-500/10 text-amber-400";

  return (
    <div className="h-full flex flex-col bg-[#0f0f12] overflow-hidden">
      {!hasScan || items.length === 0 ? (
        <div className="h-full flex flex-col items-center justify-center gap-2 text-xs text-zinc-500">
          <Sparkles className="w-6 h-6 text-zinc-600" />
          <span>{hasScan ? t("cache.empty") : t("tree.empty")}</span>
        </div>
      ) : (
        <>
          {/* Table header (only shown when scan data is present) */}
          <div className="h-9 shrink-0 grid grid-cols-[28px_1fr_110px_96px_68px_72px_92px_36px] items-center px-4 border-b border-white/[0.06] text-[11.5px] font-medium text-zinc-500 select-none">
            <div className="flex items-center">
              <input
                type="checkbox"
                checked={selected.size === items.length}
                onChange={toggleAll}
                className="cursor-pointer accent-white"
              />
            </div>
            <div className="flex items-center gap-2 min-w-0">
              <span>{t("tree.name")}</span>
              {selected.size > 0 && (
                <button
                  type="button"
                  onClick={() => onRequestClean(Array.from(selected))}
                  className="flex items-center gap-1 px-2 py-0.5 rounded-md bg-white text-[#0f0f12] text-[10.5px] font-medium hover:opacity-90 cursor-pointer font-sans tabular-nums"
                >
                  <Trash2 className="w-3 h-3" />
                  {t("cache.cleanSelected")} ({selected.size} · {formatBytes(totalSelectedBytes)})
                </button>
              )}
            </div>
            <div>Category</div>
            <div>Status</div>
            <div className="text-right">Age</div>
            <div className="text-right">{t("tree.files")}</div>
            <div className="text-right">{t("tree.allocated")}</div>
            <div className="flex justify-end">
              <button
                type="button"
                disabled={busy}
                onClick={() => void load()}
                title={t("cache.refresh")}
                aria-label={t("cache.refresh")}
                className="w-6 h-6 flex items-center justify-center rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] disabled:opacity-40 transition-colors cursor-pointer"
              >
                <RefreshCw className={`w-3 h-3 ${busy ? "animate-spin" : ""}`} />
              </button>
            </div>
          </div>

          {/* Flat rows matching Explorer */}
          <div className="flex-1 overflow-y-auto">
            {items.map((it) => {
              const checked = selected.has(it.path);
              return (
                <div
                  key={it.path}
                  onClick={() => toggle(it.path)}
                  className={`group grid grid-cols-[28px_1fr_110px_96px_68px_72px_92px_36px] items-center px-4 h-[38px] text-[12.5px] font-sans transition-colors cursor-pointer ${
                    checked
                      ? "bg-white/[0.08] text-white"
                      : "hover:bg-white/[0.04] text-zinc-200"
                  }`}
                >
                  <div className="flex items-center" onClick={(e) => e.stopPropagation()}>
                    <input
                      type="checkbox"
                      checked={checked}
                      onChange={() => toggle(it.path)}
                      className="cursor-pointer accent-white"
                    />
                  </div>
                  <div className="flex items-center gap-2 min-w-0 pr-3">
                    <FileIcon name={it.name} isDir icons={icons} className="w-4 h-4 shrink-0" />
                    <div className="min-w-0">
                      <div className="truncate leading-tight font-medium">{it.name}</div>
                      <div className="truncate text-[10.5px] text-zinc-500 leading-tight">
                        {it.path}
                      </div>
                    </div>
                  </div>
                  <div className="text-[11.5px] text-zinc-400 truncate">
                    {it.category.replace(/_/g, " ")}
                  </div>
                  <div>
                    <span
                      className={`inline-block px-2 py-0.5 rounded-md text-[10.5px] font-medium ${badgeClass(
                        it.safety
                      )}`}
                    >
                      {it.safety}
                    </span>
                  </div>
                  <div className="text-right text-[11.5px] text-zinc-500 tabular-nums">
                    {t("cache.ageDays", { days: it.age_days })}
                  </div>
                  <div className="text-right text-[11.5px] text-zinc-500 tabular-nums">
                    {formatNumber(it.file_count)}
                  </div>
                  <div className="text-right text-[12px] text-white font-medium tabular-nums">
                    {formatBytes(it.allocated_bytes)}
                  </div>
                  <div />
                </div>
              );
            })}
          </div>
        </>
      )}
    </div>
  );
}

/* ─────────────────────────── Ghost Space View ─────────────────────────── */

export function GhostSpaceView({ ghost }: { ghost: GhostBreakdown | null }) {
  const { t } = useI18n();

  if (!ghost) {
    return (
      <div className="h-full flex flex-col items-center justify-center gap-2 text-xs text-zinc-500 bg-[#0f0f12]">
        <Ghost className="w-6 h-6 text-zinc-600" />
        <span>{t("tree.empty")}</span>
      </div>
    );
  }

  const base = Math.max(ghost.total_used_bytes, 1);
  const allocPct = Math.min(100, (ghost.scanned_allocated_bytes / base) * 100);
  const vssPct = Math.min(100 - allocPct, (ghost.vss_bytes / base) * 100);
  const sysPct = Math.max(0, 100 - allocPct - vssPct);

  const rows = [
    { label: t("ghost.volumeUsed"), value: formatBytes(ghost.total_used_bytes), pct: 100, dot: "bg-zinc-400" },
    { label: t("ghost.scannedAlloc"), value: formatBytes(ghost.scanned_allocated_bytes), pct: allocPct, dot: "bg-sky-500" },
    { label: t("ghost.scannedLog"), value: formatBytes(ghost.scanned_logical_bytes), pct: (ghost.scanned_logical_bytes / base) * 100, dot: "bg-zinc-500" },
    { label: t("ghost.vss"), value: formatBytes(ghost.vss_bytes), pct: vssPct, dot: "bg-amber-500" },
    { label: t("ghost.compressed"), value: formatBytes(ghost.compressed_saved_bytes), pct: (ghost.compressed_saved_bytes / base) * 100, dot: "bg-emerald-500" },
    { label: t("ghost.sparse"), value: formatBytes(ghost.sparse_saved_bytes), pct: (ghost.sparse_saved_bytes / base) * 100, dot: "bg-teal-500" },
    { label: t("ghost.unattributed"), value: formatBytes(ghost.system_unattributed_bytes), pct: sysPct, dot: "bg-rose-500" },
    { label: t("ghost.locked"), value: formatNumber(ghost.locked_entries), pct: null as number | null, dot: "bg-zinc-600" },
  ];

  return (
    <div className="h-full flex flex-col bg-[#0f0f12] overflow-hidden">
      {/* Flat overview bar (starts cleanly right below the global toolbar) */}
      <div className="shrink-0 px-4 py-3.5 border-b border-white/[0.06] space-y-2.5">
        <div
          className="h-2.5 w-full rounded-full overflow-hidden flex"
          style={{ backgroundColor: "var(--track-bg)" }}
        >
          <div className="h-full bg-sky-500/85 transition-[width] duration-300" style={{ width: `${allocPct}%` }} />
          <div className="h-full bg-amber-500/85 transition-[width] duration-300" style={{ width: `${vssPct}%` }} />
          <div className="h-full bg-rose-500/75 transition-[width] duration-300" style={{ width: `${sysPct}%` }} />
        </div>
        <div className="flex flex-wrap items-center gap-x-5 gap-y-1 text-[11.5px] text-zinc-400 font-sans tabular-nums">
          <span className="flex items-center gap-1.5">
            <span className="w-2 h-2 rounded-full bg-sky-500" />
            {t("ghost.scannedAlloc")} ({allocPct.toFixed(1)}%)
          </span>
          <span className="flex items-center gap-1.5">
            <span className="w-2 h-2 rounded-full bg-amber-500" />
            {t("ghost.vss")} ({vssPct.toFixed(1)}%)
          </span>
          <span className="flex items-center gap-1.5">
            <span className="w-2 h-2 rounded-full bg-rose-500" />
            {t("ghost.unattributed")} ({sysPct.toFixed(1)}%)
          </span>
        </div>
      </div>

      {/* Table header */}
      <div className="h-9 shrink-0 grid grid-cols-[1fr_140px_110px] items-center px-4 border-b border-white/[0.06] text-[11.5px] font-medium text-zinc-500 select-none">
        <div>Category</div>
        <div className="text-left">%</div>
        <div className="text-right">Value</div>
      </div>

      {/* Flat rows */}
      <div className="flex-1 overflow-y-auto">
        {rows.map((r) => (
          <div
            key={r.label}
            className="grid grid-cols-[1fr_140px_110px] items-center px-4 h-10 text-[12.5px] font-sans hover:bg-white/[0.04] transition-colors"
          >
            <div className="flex items-center gap-2.5 text-zinc-200">
              <span className={`w-2 h-2 rounded-full shrink-0 ${r.dot}`} />
              <span>{r.label}</span>
            </div>
            <div className="flex items-center gap-2 pr-2">
              {r.pct !== null ? (
                <>
                  <div
                    className="flex-1 h-1.5 rounded-full overflow-hidden"
                    style={{ backgroundColor: "var(--track-bg)" }}
                  >
                    <div
                      className={`h-full rounded-full ${r.dot}`}
                      style={{ width: `${Math.min(100, Math.max(1, r.pct))}%` }}
                    />
                  </div>
                  <span className="text-[11px] text-zinc-400 tabular-nums w-10 text-right">
                    {r.pct.toFixed(1)}%
                  </span>
                </>
              ) : (
                <span className="text-[11px] text-zinc-600">—</span>
              )}
            </div>
            <div className="text-right text-[12px] font-medium text-white tabular-nums">
              {r.value}
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}

/* ─────────────────────────── History View ─────────────────────────── */

export function HistoryView() {
  const { t } = useI18n();
  const [items, setItems] = useState<CleanHistoryItem[]>([]);

  useEffect(() => {
    void invoke<CleanHistoryItem[]>("get_clean_history").then(setItems).catch(() => {});
  }, []);

  return (
    <div className="h-full flex flex-col bg-[#0f0f12] overflow-hidden">
      {items.length === 0 ? (
        <div className="h-full flex flex-col items-center justify-center gap-2 text-xs text-zinc-500">
          <History className="w-6 h-6 text-zinc-600" />
          <span>{t("history.empty")}</span>
        </div>
      ) : (
        <>
          <div className="h-9 shrink-0 grid grid-cols-[1fr_110px_120px_96px] items-center px-4 border-b border-white/[0.06] text-[11.5px] font-medium text-zinc-500 select-none">
            <div>Paths</div>
            <div>Mode</div>
            <div className="text-right">Date</div>
            <div className="text-right">Freed</div>
          </div>
          <div className="flex-1 overflow-y-auto">
            {items.map((h) => (
              <div
                key={h.id}
                className="grid grid-cols-[1fr_110px_120px_96px] items-center px-4 py-2.5 text-[12.5px] font-sans hover:bg-white/[0.04] transition-colors"
              >
                <div className="min-w-0 pr-3 space-y-0.5">
                  {h.paths.slice(0, 3).map((p) => (
                    <div key={p} className="truncate text-[11.5px] text-zinc-200">
                      {p}
                    </div>
                  ))}
                  {h.paths.length > 3 && (
                    <div className="text-[10.5px] text-zinc-500">
                      +{h.paths.length - 3} more
                    </div>
                  )}
                </div>
                <div>
                  <span className="inline-block px-2 py-0.5 rounded-md bg-white/[0.06] text-zinc-300 text-[10.5px] font-medium">
                    {h.mode === "recycle_bin" ? t("history.recycle") : t("history.permanent")}
                  </span>
                </div>
                <div className="text-right text-[11.5px] text-zinc-500 tabular-nums">
                  {formatDate(h.timestamp_secs)}
                </div>
                <div className="text-right text-[12px] font-medium text-emerald-400 tabular-nums">
                  +{formatBytes(h.freed_bytes)}
                </div>
              </div>
            ))}
          </div>
        </>
      )}
    </div>
  );
}

/* ─────────────────────────── Settings View ─────────────────────────── */

export function SettingsView({
  theme,
  onThemeChange,
}: {
  theme: ThemeId;
  onThemeChange: (id: ThemeId) => void;
}) {
  const { t, locale, setLocale } = useI18n();
  const [advOpen, setAdvOpen] = useState(false);

  return (
    <div className="h-full p-6 max-w-2xl space-y-6 overflow-y-auto">
      <h1 className="text-base font-semibold text-white">{t("settings.title")}</h1>

      <section className="space-y-3">
        <div className="text-xs font-medium text-zinc-300">{t("settings.theme")}</div>
        <div className="grid grid-cols-2 gap-2.5 max-w-sm">
          {THEMES.map((th) => {
            const active = theme === th.id;
            return (
              <button
                key={th.id}
                type="button"
                onClick={() => onThemeChange(th.id)}
                className={`flex items-center gap-2.5 px-3 py-2.5 rounded-xl border text-xs transition-colors cursor-pointer ${
                  active
                    ? "bg-white/[0.1] border-white/25 text-white"
                    : "bg-white/[0.03] border-white/[0.07] text-zinc-400 hover:text-zinc-200 hover:bg-white/[0.06]"
                }`}
              >
                <span
                  className="w-4 h-4 rounded-full border border-white/20 shrink-0"
                  style={{ backgroundColor: th.swatch }}
                />
                <span className="truncate">{th.label}</span>
              </button>
            );
          })}
        </div>
      </section>

      <section className="space-y-2">
        <div className="text-xs font-medium text-zinc-300">{t("settings.language")}</div>
        <Select
          value={locale}
          onChange={(v) => setLocale(v as LocaleId)}
          options={LOCALES.map((l) => ({ value: l.id, label: l.label }))}
          className="w-56"
          fullWidth
        />
      </section>

      <section className="space-y-2 pt-2 border-t border-white/[0.07]">
        <button
          type="button"
          onClick={() => setAdvOpen((v) => !v)}
          className="flex items-center gap-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-200 cursor-pointer select-none"
        >
          <ChevronRight
            className={`w-3.5 h-3.5 transition-transform duration-150 ${
              advOpen ? "rotate-90" : ""
            }`}
          />
          <span>{t("settings.advanced")}</span>
        </button>

        <AnimatePresence initial={false}>
          {advOpen && (
            <motion.div
              initial={{ height: 0, opacity: 0 }}
              animate={{ height: "auto", opacity: 1 }}
              exit={{ height: 0, opacity: 0 }}
              transition={{ duration: 0.16, ease: [0.22, 1, 0.36, 1] }}
              className="overflow-hidden"
            >
              <div className="space-y-2.5 pt-2 text-xs text-zinc-400">
                <div className="p-3 rounded-xl bg-white/[0.03] border border-white/[0.07] flex items-center justify-between gap-3">
                  <div className="min-w-0">
                    <div className="text-white font-medium">{t("settings.explorerMenu")}</div>
                    <div className="text-[11px] text-zinc-500 mt-0.5">
                      {t("settings.explorerMenuDesc")}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      type="button"
                      onClick={() => void invoke("register_explorer_context_menu", { enable: true })}
                      className="px-2.5 py-1 rounded-md bg-white text-[#0f0f12] text-[11px] font-medium hover:opacity-90 cursor-pointer"
                    >
                      {t("settings.register")}
                    </button>
                    <button
                      type="button"
                      onClick={() => void invoke("register_explorer_context_menu", { enable: false })}
                      className="px-2.5 py-1 rounded-md bg-white/[0.06] hover:bg-white/[0.1] text-zinc-300 text-[11px] cursor-pointer"
                    >
                      {t("settings.unregister")}
                    </button>
                  </div>
                </div>
                <div className="p-3 rounded-xl bg-white/[0.03] border border-white/[0.07] flex items-start gap-2.5">
                  <ShieldCheck className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
                  <span>{t("settings.elevationNote")}</span>
                </div>
                <div className="p-3 rounded-xl bg-white/[0.03] border border-white/[0.07]">
                  {t("settings.cacheNote")}
                </div>
              </div>
            </motion.div>
          )}
        </AnimatePresence>
      </section>
    </div>
  );
}
