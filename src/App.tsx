import { useVirtualizer } from "@tanstack/react-virtual";
import { AnimatePresence, LayoutGroup, motion } from "framer-motion";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  ArrowUp,
  ChevronRight,
  Copy,
  Download,
  Filter,
  FolderOpen,
  HardDrive,
  RefreshCw,
  Search,
  Terminal,
  Trash2,
  X,
  Zap,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { AnimatedNumber } from "./components/AnimatedNumber";
import { CleanPreviewModal } from "./components/CleanPreviewModal";
import { ContextMenu, type ContextMenuItem, type ContextMenuState } from "./components/ContextMenu";
import { DepthSlider } from "./components/DepthSlider";
import { FileIcon, prefetchShellIcons } from "./components/FileIcon";
import {
  DevCachesView,
  DuplicatesView,
  GhostSpaceView,
  HistoryView,
  SettingsView,
} from "./components/SecondaryViews";
import { LucidLogo } from "./components/LucidLogo";
import { Select } from "./components/Select";
import { Titlebar } from "./components/Titlebar";
import { TreemapWebGL } from "./components/TreemapWebGL";
import { UpdateModal, type UpdateCheckResult } from "./components/UpdateModal";
import {
  formatBytes,
  formatDate,
  formatDuration,
  formatNumber,
  intToHex,
} from "./lib/format";
import { useI18n } from "./lib/i18n";
import { applyTheme, getStoredTheme, type ThemeId } from "./lib/theme";
import type {
  AppTab,
  BreadcrumbItem,
  ChildrenPage,
  CleanActionMode,
  CleanPlan,
  EntryDto,
  ExtStat,
  ScanProgressPayload,
  ScanSummary,
  SortField,
  SortOrder,
  VolumeInfo,
} from "./types";

export function App() {
  const { t } = useI18n();
  const [theme, setTheme] = useState<ThemeId>(getStoredTheme);
  const [isBooting, setIsBooting] = useState(true);
  const [activeTab, setActiveTab] = useState<AppTab>("explorer");

  const [volumes, setVolumes] = useState<VolumeInfo[]>([]);
  const [targetPath, setTargetPath] = useState("");
  const [summary, setSummary] = useState<ScanSummary | null>(null);
  const [scanVersion, setScanVersion] = useState(0);
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<ScanProgressPayload | null>(null);

  // Explorer state (synchronized 3 panes)
  const [rootId, setRootId] = useState(0);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [breadcrumbs, setBreadcrumbs] = useState<BreadcrumbItem[]>([]);
  const [entries, setEntries] = useState<EntryDto[]>([]);
  const [shellIcons, setShellIcons] = useState<Map<string, string>>(() => new Map());
  const [extensions, setExtensions] = useState<ExtStat[]>([]);
  const [extFilter, setExtFilter] = useState<string | null>(null);
  const [sortBy, setSortBy] = useState<SortField>("allocated");
  const [sortOrder, setSortOrder] = useState<SortOrder>("desc");
  const [searchQuery, setSearchQuery] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const [quickFilter, setQuickFilter] = useState<
    "all" | "gt100m" | "gt1g" | "older1y" | "empty_dirs" | "top100"
  >("all");
  const searchInputRef = useRef<HTMLInputElement>(null);
  const [treemapDepth, setTreemapDepth] = useState(5);
  const [treemapSize, setTreemapSize] = useState({ w: 1200, h: 320 });

  // Resizable splitters
  const [topPct, setTopPct] = useState(() => Number(localStorage.getItem("luciddisk.topPct")) || 54);
  const [leftPct, setLeftPct] = useState(() => Number(localStorage.getItem("luciddisk.leftPct")) || 72);

  // Dry-run cleanup modal
  const [cleanOpen, setCleanOpen] = useState(false);
  const [cleanPlan, setCleanPlan] = useState<CleanPlan | null>(null);
  const [cleanBusy, setCleanBusy] = useState(false);
  const [cleanPaths, setCleanPaths] = useState<string[]>([]);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);

  const treeScrollRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => setIsBooting(false), 950);
    return () => window.clearTimeout(timer);
  }, []);

  useEffect(() => {
    applyTheme(theme);
  }, [theme]);

  useEffect(() => {
    void invoke<VolumeInfo[]>("get_volumes")
      .then((vols) => {
        setVolumes(vols);
        if (vols.length > 0 && !targetPath) {
          setTargetPath(vols[0].root_path);
        }
      })
      .catch(() => {});

    // Silent background update check against GitHub Releases.
    void invoke<UpdateCheckResult>("check_for_updates")
      .then((res) => {
        if (res?.update_available) setUpdateInfo(res);
      })
      .catch(() => {});

    // Auto-scan when launched from Windows Explorer context menu ("Analyze with LucidDisk").
    void invoke<string | null>("get_startup_path")
      .then((p) => {
        if (p) {
          setTargetPath(p);
          void startScan(p, false);
        }
      })
      .catch(() => {});

    const unlistenProgress = listen<ScanProgressPayload>("scan-progress", (evt) => {
      setProgress(evt.payload);
    });
    const unlistenTick = listen<ScanSummary>("scan-snapshot-tick", (evt) => {
      setSummary(evt.payload);
      setScanVersion((v) => v + 1);
      void invoke<ExtStat[]>("get_extensions", { limit: 150 })
        .then(setExtensions)
        .catch(() => {});
    });
    return () => {
      void unlistenProgress.then((fn) => fn());
      void unlistenTick.then((fn) => fn());
    };
  }, []);

  // Prefetch real Windows shell icons once per extension (cached in Rust + JS).
  useEffect(() => {
    if (entries.length === 0) return;
    let cancelled = false;
    void prefetchShellIcons(entries).then((map) => {
      if (!cancelled && map.size !== shellIcons.size) {
        setShellIcons(map);
      }
    });
    return () => {
      cancelled = true;
    };
  }, [entries]);

  const loadFolder = useCallback(
    async (
      folderId: number,
      sBy: SortField = sortBy,
      sOrd: SortOrder = sortOrder,
      ext: string | null = extFilter
    ) => {
      try {
        const [page, crumbs] = await Promise.all([
          invoke<ChildrenPage>("get_children_page", {
            parentId: folderId,
            offset: 0,
            limit: 5000,
            sortBy: sBy,
            sortOrder: sOrd,
            extFilter: ext,
          }),
          invoke<BreadcrumbItem[]>("get_breadcrumbs", { nodeId: folderId }),
        ]);
        setEntries(page.entries);
        setBreadcrumbs(crumbs);
      } catch {
        setEntries([]);
      }
    },
    [sortBy, sortOrder, extFilter]
  );

  // Keyboard shortcuts: Ctrl+F (search), Backspace (parent dir), Escape (clear/close).
  // Intentionally NO Delete shortcut to prevent accidental deletions.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const typing =
        target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA");

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        setActiveTab("explorer");
        setSearchOpen(true);
        window.requestAnimationFrame(() => searchInputRef.current?.focus());
        return;
      }
      if (e.key === "Escape") {
        if (contextMenu) {
          setContextMenu(null);
          return;
        }
        if (searchQuery || searchOpen || extFilter || quickFilter !== "all") {
          setSearchQuery("");
          setSearchOpen(false);
          setExtFilter(null);
          setQuickFilter("all");
        }
        return;
      }
      if (e.key === "Backspace" && !typing && activeTab === "explorer" && rootId !== 0) {
        e.preventDefault();
        const prev = breadcrumbs[breadcrumbs.length - 2];
        if (prev) setRootId(prev.id);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [activeTab, rootId, breadcrumbs, contextMenu, searchQuery, searchOpen, extFilter, quickFilter]);

  // Reload directory entries, quick filters, Top 100 files, or instant search results.
  useEffect(() => {
    if (!summary) return;
    if (quickFilter === "top100" && !searchQuery.trim()) {
      void invoke<EntryDto[]>("get_top_files", { limit: 100 })
        .then(setEntries)
        .catch(() => {});
      return;
    }
    if (searchQuery.trim().length > 0 || quickFilter !== "all") {
      const nowSecs = Math.floor(Date.now() / 1000);
      const minBytes =
        quickFilter === "gt1g"
          ? 1024 * 1024 * 1024
          : quickFilter === "gt100m"
          ? 100 * 1024 * 1024
          : 0;
      const olderThanSecs =
        quickFilter === "older1y" ? nowSecs - 365 * 86400 : 0;
      const timer = setTimeout(() => {
        void invoke<EntryDto[]>("search_entries", {
          query: searchQuery,
          limit: 500,
          extFilter,
          minBytes,
          olderThanSecs,
          emptyDirsOnly: quickFilter === "empty_dirs",
        })
          .then(setEntries)
          .catch(() => {});
      }, searchQuery.trim() ? 80 : 0);
      return () => clearTimeout(timer);
    }
    void loadFolder(rootId, sortBy, sortOrder, extFilter);
  }, [summary, scanVersion, rootId, sortBy, sortOrder, extFilter, searchQuery, quickFilter, loadFolder]);

  const startScan = async (path: string, forceFull = false) => {
    if (!path || scanning) return;
    setScanning(true);
    setProgress(null);
    setRootId(0);
    setSelectedId(null);
    setSearchQuery("");
    setExtFilter(null);
    try {
      const res = await invoke<ScanSummary>("start_scan", { path, forceFull });
      setSummary(res);
      setScanVersion((v) => v + 1);
      const exts = await invoke<ExtStat[]>("get_extensions", { limit: 150 });
      setExtensions(exts);
      await loadFolder(0, sortBy, sortOrder, null);
    } catch (e) {
      console.error(e);
    } finally {
      setScanning(false);
    }
  };

  const pickFolder = async () => {
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked === "string" && picked) {
      setTargetPath(picked);
      void startScan(picked, true);
    }
  };

  const requestClean = async (paths: string[]) => {
    if (paths.length === 0) return;
    setCleanPaths(paths);
    const plan = await invoke<CleanPlan>("clean_dry_run", { paths });
    setCleanPlan(plan);
    setCleanOpen(true);
  };

  const executeCleanConfirmed = async (mode: CleanActionMode) => {
    setCleanBusy(true);
    try {
      await invoke("clean_execute", { paths: cleanPaths, mode });
      setCleanOpen(false);
      setCleanPlan(null);
      if (targetPath) {
        void startScan(targetPath, true);
      }
    } finally {
      setCleanBusy(false);
    }
  };

  const handleSort = (field: SortField) => {
    if (sortBy === field) {
      setSortOrder((o) => (o === "desc" ? "asc" : "desc"));
    } else {
      setSortBy(field);
      setSortOrder(field === "name" ? "asc" : "desc");
    }
  };

  const openSelectedAction = async (kind: "explorer" | "terminal" | "trash", nodeId: number) => {
    const p = await invoke<string>("get_node_path", { nodeId });
    if (kind === "explorer") {
      await invoke("open_in_explorer", { path: p });
    } else if (kind === "terminal") {
      await invoke("open_in_terminal", { path: p });
    } else {
      await requestClean([p]);
    }
  };

  const openEntryContextMenu = (e: React.MouseEvent, item: EntryDto) => {
    e.preventDefault();
    e.stopPropagation();
    setSelectedId(item.id);
    const items: ContextMenuItem[] = [];
    if (item.is_dir) {
      items.push({
        id: "open",
        label: t("ctx.openFolder"),
        icon: <FolderOpen className="w-3.5 h-3.5" />,
        variant: "primary",
        onSelect: () => {
          setRootId(item.id);
          setSearchQuery("");
        },
      });
    }
    items.push(
      {
        id: "explorer",
        label: t("ctx.showInExplorer"),
        icon: <FolderOpen className="w-3.5 h-3.5" />,
        onSelect: () => void openSelectedAction("explorer", item.id),
      },
      {
        id: "terminal",
        label: t("ctx.openTerminal"),
        icon: <Terminal className="w-3.5 h-3.5" />,
        onSelect: () => void openSelectedAction("terminal", item.id),
      },
      {
        id: "copy-path",
        label: t("ctx.copyPath"),
        icon: <Copy className="w-3.5 h-3.5" />,
        onSelect: () => {
          void invoke<string>("get_node_path", { nodeId: item.id })
            .then((p) => navigator.clipboard.writeText(p))
            .catch(() => {});
        },
      }
    );
    if (!item.is_dir && item.extension) {
      items.push({
        id: "filter-ext",
        label: t("ctx.filterExt", { ext: item.extension }),
        icon: <Filter className="w-3.5 h-3.5" />,
        onSelect: () => setExtFilter(`.${item.extension}`),
      });
    }
    items.push(
      { type: "separator" },
      {
        id: "trash",
        label: t("ctx.trash"),
        icon: <Trash2 className="w-3.5 h-3.5" />,
        variant: "danger",
        onSelect: () => void openSelectedAction("trash", item.id),
      }
    );

    setContextMenu({
      x: e.clientX,
      y: e.clientY,
      header: (
        <div className="flex items-center gap-2 min-w-0">
          <FileIcon name={item.name} isDir={item.is_dir} icons={shellIcons} className="w-4 h-4 shrink-0" />
          <div className="min-w-0">
            <div className="text-xs font-medium text-white truncate">{item.name}</div>
            <div className="text-[10.5px] text-zinc-500 font-sans tabular-nums">
              {formatBytes(item.allocated_size)}
            </div>
          </div>
        </div>
      ),
      items,
    });
  };

  const handleExport = async (kind: "csv" | "json" | "svg") => {
    if (!summary) return;
    const ext = kind;
    const target = await save({
      defaultPath: `luciddisk-report.${ext}`,
      filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
    });
    if (!target) return;
    if (kind === "csv") await invoke("export_csv", { targetPath: target });
    else if (kind === "json") await invoke("export_json", { targetPath: target });
    else
      await invoke("export_treemap_svg_file", {
        rootId,
        width: treemapSize.w,
        height: treemapSize.h,
        targetPath: target,
      });
  };

  // Drag handlers for resizable WinDirStat splitters.
  const startHorizDrag = (e: React.MouseEvent) => {
    e.preventDefault();
    const startY = e.clientY;
    const startPct = topPct;
    const h = window.innerHeight - 96;
    const onMove = (ev: MouseEvent) => {
      const next = Math.min(80, Math.max(25, startPct + ((ev.clientY - startY) / h) * 100));
      setTopPct(next);
      localStorage.setItem("luciddisk.topPct", String(Math.round(next)));
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  const startVertDrag = (e: React.MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startPct = leftPct;
    const w = window.innerWidth;
    const onMove = (ev: MouseEvent) => {
      const next = Math.min(85, Math.max(45, startPct + ((ev.clientX - startX) / w) * 100));
      setLeftPct(next);
      localStorage.setItem("luciddisk.leftPct", String(Math.round(next)));
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  const rowVirtualizer = useVirtualizer({
    count: entries.length,
    getScrollElement: () => treeScrollRef.current,
    estimateSize: () => 32,
    overscan: 16,
  });

  const maxExtAlloc = extensions[0]?.allocated_size || 1;
  const methodLabel = summary ? t(`method.${summary.scan_method}`) : "";

  return (
    <LayoutGroup>
      <div className="h-screen w-screen flex flex-col bg-[#0f0f12] text-zinc-100 overflow-hidden relative">
        <AnimatePresence>
          {isBooting && (
            <motion.div
              key="splash"
              data-tauri-drag-region
              initial={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.28, ease: [0.22, 1, 0.36, 1] }}
              className="fixed inset-0 z-50 bg-[#0f0f12] flex flex-col items-center justify-center gap-5 select-none"
            >
              <motion.div
                layoutId="lucid-brand-mark"
                initial={{ scale: 0.88, opacity: 0.85 }}
                animate={{ scale: 1, opacity: 1 }}
                transition={{ type: "spring", stiffness: 240, damping: 26, mass: 0.9 }}
                className="relative z-10 w-14 h-14 flex items-center justify-center drop-shadow-[0_12px_28px_rgba(255,255,255,0.16)]"
              >
                <LucidLogo className="w-14 h-14" />
              </motion.div>

              <motion.div
                initial={{ opacity: 0, y: 6 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.32, ease: [0.22, 1, 0.36, 1] }}
                className="relative z-10 flex flex-col items-center gap-3"
              >
                <span className="text-sm font-semibold tracking-tight text-white/95">
                  LucidDisk
                </span>
                <div className="w-28 h-[2px] rounded-full bg-white/[0.08] overflow-hidden">
                  <motion.div
                    initial={{ x: "-100%" }}
                    animate={{ x: "0%" }}
                    transition={{ duration: 0.85, ease: [0.22, 1, 0.36, 1] }}
                    className="h-full w-full bg-white/80 rounded-full"
                  />
                </div>
              </motion.div>
            </motion.div>
          )}
        </AnimatePresence>

        {!isBooting && (
          <motion.div
            key="app-shell"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            transition={{ duration: 0.32, ease: [0.22, 1, 0.36, 1] }}
            className="h-screen w-screen flex flex-col bg-[#0f0f12] text-zinc-100 overflow-hidden"
          >
            <Titlebar
              activeTab={activeTab}
              onTabChange={setActiveTab}
              updateAvailable={Boolean(updateInfo?.update_available)}
              onOpenUpdate={() => setUpdateModalOpen(true)}
            />

      {/* Top Action Toolbar */}
      <div className="h-11 shrink-0 flex items-center gap-2 px-3 bg-[#111115] border-b border-white/[0.07]">
        <Select
          variant="ghost"
          value={targetPath}
          onChange={(v) => {
            if (v === "__browse__") {
              void pickFolder();
            } else {
              setTargetPath(v);
            }
          }}
          placeholder={t("bar.selectVolume")}
          options={[
            ...volumes.map((v) => ({
              value: v.root_path,
              label: `${v.root_path} ${v.label}`,
              sublabel: `${formatBytes(v.used_bytes)} / ${formatBytes(v.total_bytes)}`,
              progress: v.total_bytes > 0 ? (v.used_bytes / v.total_bytes) * 100 : 0,
            })),
            ...(targetPath && !volumes.some((v) => v.root_path === targetPath)
              ? [{ value: targetPath, label: targetPath, sublabel: t("method.folder_scan") }]
              : []),
            { value: "__browse__", label: t("bar.browseFolder") },
          ]}
        />

        {/* Status Strip (clean typography + zero-re-render AnimatedNumber ticker) */}
        <div className="flex items-center gap-2 text-[11.5px] text-zinc-400 font-sans tabular-nums min-w-0">
          {scanning && progress && (
            <span className="flex items-center gap-2 truncate">
              <RefreshCw className="w-3 h-3 animate-spin text-sky-400 shrink-0" />
              <AnimatedNumber
                value={progress.files_seen}
                format={(n) => formatNumber(Math.round(n))}
                className="text-zinc-200 font-medium"
              />
              <span className="text-zinc-600">·</span>
              <AnimatedNumber value={progress.bytes_seen} format={formatBytes} />
            </span>
          )}
          {!scanning && summary && (
            <span className="flex items-center gap-2 truncate">
              <AnimatedNumber
                value={summary.scan_duration_ms}
                format={(n) => formatDuration(Math.round(n))}
              />
              <span className="text-zinc-600">·</span>
              <span>
                <AnimatedNumber
                  value={summary.total_files}
                  format={(n) => formatNumber(Math.round(n))}
                />{" "}
                files
              </span>
              <span className="text-zinc-600">·</span>
              <AnimatedNumber
                value={summary.total_allocated_bytes}
                format={formatBytes}
                className="text-zinc-200 font-medium"
              />
            </span>
          )}
        </div>

        {/* Right group: clean Filter, Export dropdown, collapsible search, icon-only Scan */}
        <div className="ml-auto flex items-center gap-1 shrink-0">
          {summary && (
            <>
              <Select
                variant="ghost"
                value={quickFilter}
                onChange={(v) => setQuickFilter(v as typeof quickFilter)}
                options={[
                  { value: "all", label: t("filter.all") },
                  { value: "top100", label: t("filter.top100") },
                  { value: "gt100m", label: t("filter.gt100m") },
                  { value: "gt1g", label: t("filter.gt1g") },
                  { value: "older1y", label: t("filter.older1y") },
                  { value: "empty_dirs", label: t("filter.emptyDirs") },
                ]}
              />
              <Select
                variant="ghost"
                value=""
                onChange={(v) => {
                  if (v === "csv" || v === "json" || v === "svg") {
                    void handleExport(v);
                  }
                }}
                placeholder={t("bar.export")}
                options={[
                  { value: "csv", label: "CSV", sublabel: "Spreadsheet report" },
                  { value: "json", label: "JSON", sublabel: "Structured audit data" },
                  { value: "svg", label: "SVG", sublabel: "Vector treemap image" },
                ]}
              />
            </>
          )}

          {/* Collapsible icon-to-bar search */}
          <div className="flex items-center">
            <AnimatePresence initial={false} mode="wait">
              {searchOpen || searchQuery ? (
                <motion.div
                  key="search-expanded"
                  initial={{ width: 28, opacity: 0.6 }}
                  animate={{ width: "min(240px, 24vw)", opacity: 1 }}
                  exit={{ width: 28, opacity: 0 }}
                  transition={{ type: "spring", stiffness: 480, damping: 36 }}
                  className="relative overflow-hidden"
                >
                  <Search className="w-3.5 h-3.5 text-zinc-500 absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
                  <input
                    ref={searchInputRef}
                    autoFocus
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    onBlur={() => {
                      if (!searchQuery.trim()) setSearchOpen(false);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") {
                        setSearchQuery("");
                        setSearchOpen(false);
                      }
                    }}
                    placeholder={t("bar.searchPlaceholder")}
                    className="w-full h-7 pl-8 pr-6 rounded-lg bg-white/[0.04] border border-white/10 text-[11.5px] text-white placeholder:text-zinc-500 outline-none focus:border-white/25"
                  />
                  <button
                    type="button"
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => {
                      setSearchQuery("");
                      setSearchOpen(false);
                    }}
                    className="absolute right-2 top-1/2 -translate-y-1/2 text-zinc-500 hover:text-white cursor-pointer"
                    aria-label="Close search"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </motion.div>
              ) : (
                <motion.button
                  key="search-collapsed"
                  type="button"
                  initial={{ opacity: 0.7 }}
                  animate={{ opacity: 1 }}
                  exit={{ opacity: 0 }}
                  transition={{ duration: 0.12 }}
                  onClick={() => {
                    setSearchOpen(true);
                    window.requestAnimationFrame(() => searchInputRef.current?.focus());
                  }}
                  title={t("bar.searchPlaceholder")}
                  aria-label={t("bar.searchPlaceholder")}
                  className="w-7 h-7 flex items-center justify-center rounded-lg text-zinc-400 hover:text-white hover:bg-white/[0.06] transition-colors cursor-pointer"
                >
                  <Search className="w-3.5 h-3.5" />
                </motion.button>
              )}
            </AnimatePresence>
          </div>

          {scanning ? (
            <button
              type="button"
              onClick={() => void invoke("cancel_scan")}
              title={t("bar.cancel")}
              aria-label={t("bar.cancel")}
              className="w-7 h-7 flex items-center justify-center text-rose-500 hover:text-rose-400 transition-colors cursor-pointer"
            >
              <X className="w-4 h-4" />
            </button>
          ) : (
            <button
              type="button"
              disabled={!targetPath}
              onClick={() => void startScan(targetPath, false)}
              title={summary ? t("bar.rescan") : t("bar.scan")}
              aria-label={summary ? t("bar.rescan") : t("bar.scan")}
              className="w-7 h-7 flex items-center justify-center rounded-lg bg-white text-[#0f0f12] hover:opacity-90 disabled:opacity-40 transition-opacity cursor-pointer"
            >
              {summary ? (
                <RefreshCw className="w-3.5 h-3.5" />
              ) : (
                <Zap className="w-3.5 h-3.5" />
              )}
            </button>
          )}
        </div>
      </div>

      {/* Main Content Area */}
      <main className="flex-1 min-h-0 overflow-hidden">
        {activeTab === "explorer" && (
          <div className="h-full flex flex-col">
            {/* TOP HALF: Directory Tree (left) + Extensions (right) */}
            <div className="flex min-h-0" style={{ height: `${topPct}%` }}>
              {/* Left Pane: Virtualized Directory Tree */}
              <section
                className="flex flex-col min-w-0 bg-[#0f0f12]"
                style={{ width: `${leftPct}%` }}
              >
                {/* Contextual breadcrumb bar (only visible when zoomed into a subfolder or filtered) */}
                {(rootId !== 0 || extFilter) && (
                  <div className="h-8 shrink-0 flex items-center gap-1 px-4 border-b border-white/[0.06] bg-white/[0.015] text-[11.5px] overflow-x-auto no-scrollbar">
                    {rootId !== 0 && (
                      <>
                        <button
                          type="button"
                          onClick={() => {
                            const prev = breadcrumbs[breadcrumbs.length - 2];
                            if (prev) setRootId(prev.id);
                          }}
                          className="p-1 -ml-1 rounded text-zinc-400 hover:text-white hover:bg-white/[0.06] cursor-pointer shrink-0"
                          title={t("tree.up")}
                        >
                          <ArrowUp className="w-3.5 h-3.5" />
                        </button>
                        {breadcrumbs.map((b, i) => (
                          <div key={b.id} className="flex items-center gap-1 shrink-0">
                            {i > 0 && <ChevronRight className="w-3 h-3 text-zinc-600" />}
                            <button
                              type="button"
                              onClick={() => {
                                setRootId(b.id);
                                setSearchQuery("");
                              }}
                              className={`px-1.5 py-0.5 rounded hover:bg-white/[0.06] cursor-pointer ${
                                i === breadcrumbs.length - 1
                                  ? "text-white font-medium"
                                  : "text-zinc-400"
                              }`}
                            >
                              {b.name}
                            </button>
                          </div>
                        ))}
                      </>
                    )}
                    {extFilter && (
                      <button
                        type="button"
                        onClick={() => setExtFilter(null)}
                        className="ml-auto flex items-center gap-1 px-2 py-0.5 rounded-md bg-sky-500/15 text-sky-300 border border-sky-500/25 text-[10.5px] cursor-pointer shrink-0"
                      >
                        {extFilter}
                        <X className="w-2.5 h-2.5" />
                      </button>
                    )}
                  </div>
                )}

                {/* Table header (clean LucidFS style with animated sort chevrons) */}
                <div className="h-9 shrink-0 grid grid-cols-[1fr_104px_90px_90px_60px_96px_76px] items-center px-4 border-b border-white/[0.06] text-[11.5px] font-medium text-zinc-500 select-none">
                  {(
                    [
                      { key: "name", label: t("tree.name"), align: "justify-start text-left", afterPercent: false },
                      { key: "allocated", label: t("tree.allocated"), align: "justify-end text-right", afterPercent: true },
                      { key: "logical", label: t("tree.logical"), align: "justify-end text-right", afterPercent: false },
                      { key: "files", label: t("tree.files"), align: "justify-end text-right", afterPercent: false },
                      { key: "modified", label: t("tree.modified"), align: "justify-end text-right", afterPercent: false },
                    ] as const
                  ).map((col) => (
                    <div key={col.key} className="contents">
                      {col.afterPercent && <div className="text-left">{t("tree.percent")}</div>}
                      <button
                        type="button"
                        onClick={() => handleSort(col.key)}
                        className={`w-full inline-flex items-center gap-1 ${col.align} hover:text-zinc-200 transition-colors cursor-pointer truncate ${
                          sortBy === col.key ? "text-zinc-200" : ""
                        }`}
                      >
                        <span>{col.label}</span>
                        <AnimatePresence initial={false}>
                          {sortBy === col.key && (
                            <motion.svg
                              key="sort-arrow"
                              viewBox="0 0 12 12"
                              initial={{ opacity: 0, scale: 0.6 }}
                              animate={{ opacity: 1, scale: 1, rotate: sortOrder === "asc" ? 0 : 180 }}
                              exit={{ opacity: 0, scale: 0.6 }}
                              transition={{ type: "spring", stiffness: 520, damping: 30 }}
                              className="w-3 h-3 shrink-0 text-zinc-300"
                              fill="none"
                            >
                              <path
                                d="M2.5 7.5L6 4L9.5 7.5"
                                stroke="currentColor"
                                strokeWidth="1.6"
                                strokeLinecap="round"
                                strokeLinejoin="round"
                              />
                            </motion.svg>
                          )}
                        </AnimatePresence>
                      </button>
                    </div>
                  ))}
                  <div className="text-right pr-1" />
                </div>

                {/* Virtualized rows */}
                <div ref={treeScrollRef} className="flex-1 overflow-y-auto relative">
                  {!summary ? (
                    <div className="h-full flex flex-col items-center justify-center p-6 text-center select-none">
                      <HardDrive className="w-7 h-7 text-zinc-400 mb-3" />
                      <div className="text-sm font-semibold text-white">
                        {t("tree.emptyTitle")}
                      </div>
                      <p className="text-xs text-zinc-500 mt-1 max-w-xs">
                        {t("tree.empty")}
                      </p>
                      <motion.button
                        type="button"
                        whileTap={{ scale: 0.97 }}
                        disabled={!targetPath || scanning}
                        onClick={() => void startScan(targetPath, false)}
                        className="mt-4 flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-semibold bg-white hover:bg-zinc-200 text-[#0f0f12] disabled:opacity-40 transition-colors cursor-pointer"
                      >
                        <Zap className="w-3.5 h-3.5" />
                        <span>
                          {t("bar.scan")}
                          {targetPath ? ` ${targetPath}` : ""}
                        </span>
                      </motion.button>
                    </div>
                  ) : (
                    <div
                      style={{
                        height: `${rowVirtualizer.getTotalSize()}px`,
                        position: "relative",
                        width: "100%",
                      }}
                    >
                      {rowVirtualizer.getVirtualItems().map((vRow) => {
                        const item = entries[vRow.index];
                        if (!item) return null;
                        const active = selectedId === item.id;
                        return (
                          <div
                            key={item.id}
                            onClick={() => setSelectedId(item.id)}
                            onContextMenu={(e) => openEntryContextMenu(e, item)}
                            onDoubleClick={() => {
                              if (item.is_dir) {
                                setRootId(item.id);
                                setSearchQuery("");
                              }
                            }}
                            style={{
                              position: "absolute",
                              top: 0,
                              left: 0,
                              width: "100%",
                              height: `${vRow.size}px`,
                              transform: `translateY(${vRow.start}px)`,
                            }}
                            className={`group grid grid-cols-[1fr_104px_90px_90px_60px_96px_76px] items-center px-4 text-[12.5px] transition-colors cursor-pointer ${
                              active ? "bg-white/[0.09] text-white" : "hover:bg-white/[0.04] text-zinc-200"
                            }`}
                          >
                            <div className="flex items-center gap-2 min-w-0 pr-2">
                              <FileIcon
                                name={item.name}
                                isDir={item.is_dir}
                                icons={shellIcons}
                                className="w-4 h-4 shrink-0"
                              />
                              <span className="truncate">{item.name}</span>
                            </div>
                            <div className="flex items-center gap-1.5 pr-2">
                              <div
                                className="flex-1 h-1.5 rounded-full overflow-hidden"
                                style={{ backgroundColor: "var(--track-bg)" }}
                              >
                                <div
                                  className="h-full w-full rounded-full origin-left transition-transform duration-200 ease-out will-change-transform"
                                  style={{
                                    transform: `scaleX(${Math.max(0.01, item.percent_of_parent / 100)})`,
                                    backgroundColor: intToHex(item.color),
                                  }}
                                />
                              </div>
                              <AnimatedNumber
                                value={item.percent_of_parent}
                                format={(n) => `${n.toFixed(0)}%`}
                                className="text-[11px] font-sans text-zinc-400 w-9 text-right"
                              />
                            </div>
                            <div className="text-right font-sans text-[12px] text-white">
                              <AnimatedNumber value={item.allocated_size} format={formatBytes} />
                            </div>
                            <div className="text-right font-sans text-[12px] text-zinc-400">
                              <AnimatedNumber value={item.logical_size} format={formatBytes} />
                            </div>
                            <div className="text-right font-sans text-[11.5px] text-zinc-500">
                              <AnimatedNumber
                                value={item.file_count}
                                format={(n) => formatNumber(Math.round(n))}
                              />
                            </div>
                            <div className="text-right text-[11px] text-zinc-500 font-sans">
                              {formatDate(item.mtime_secs)}
                            </div>
                            <div className="flex items-center justify-end gap-0.5 opacity-0 group-hover:opacity-100 transition-opacity">
                              <button
                                type="button"
                                title={t("tree.openExplorer")}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  void openSelectedAction("explorer", item.id);
                                }}
                                className="p-1 rounded hover:bg-white/[0.1] text-zinc-400 hover:text-white cursor-pointer"
                              >
                                <FolderOpen className="w-3 h-3" />
                              </button>
                              <button
                                type="button"
                                title={t("tree.openTerminal")}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  void openSelectedAction("terminal", item.id);
                                }}
                                className="p-1 rounded hover:bg-white/[0.1] text-zinc-400 hover:text-white cursor-pointer"
                              >
                                <Terminal className="w-3 h-3" />
                              </button>
                              <button
                                type="button"
                                title={t("tree.trash")}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  void openSelectedAction("trash", item.id);
                                }}
                                className="p-1 rounded hover:bg-rose-500/20 text-zinc-400 hover:text-rose-300 cursor-pointer"
                              >
                                <Trash2 className="w-3 h-3" />
                              </button>
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              </section>

              {/* Vertical Splitter */}
              <div
                onMouseDown={startVertDrag}
                className="w-1 shrink-0 bg-white/[0.06] hover:bg-sky-400/50 transition-colors cursor-col-resize"
              />

              {/* Right Pane: Extensions List */}
              <section className="flex-1 min-w-[220px] flex flex-col bg-[#111115]">
                <div className="h-9 shrink-0 flex items-center justify-between px-4 border-b border-white/[0.06] text-[11.5px] font-medium text-zinc-400 select-none">
                  <span>{t("ext.title")}</span>
                  {extFilter && (
                    <button
                      type="button"
                      onClick={() => setExtFilter(null)}
                      className="text-[11px] text-sky-400 hover:underline cursor-pointer"
                    >
                      {t("ext.clearFilter")}
                    </button>
                  )}
                </div>
                <div className="flex-1 overflow-y-auto p-1.5 space-y-0.5">
                  {extensions.map((ext) => {
                    const active = extFilter === ext.extension;
                    const hex = intToHex(ext.color);
                    const wPct = Math.max(2, (ext.allocated_size / maxExtAlloc) * 100);
                    return (
                      <button
                        key={ext.ext_id}
                        type="button"
                        onClick={() =>
                          setExtFilter((cur) => (cur === ext.extension ? null : ext.extension))
                        }
                        className={`w-full px-2 py-1.5 rounded-lg text-left transition-colors cursor-pointer ${
                          active ? "bg-white/[0.11]" : "hover:bg-white/[0.05]"
                        }`}
                      >
                        <div className="flex items-center justify-between text-[11.5px]">
                          <span className="flex items-center gap-2 min-w-0">
                            <span
                              className="w-2.5 h-2.5 rounded-sm shrink-0"
                              style={{ backgroundColor: hex }}
                            />
                            <span className="font-sans font-medium text-zinc-200 truncate">
                              {ext.extension}
                            </span>
                          </span>
                          <AnimatedNumber
                            value={ext.allocated_size}
                            format={formatBytes}
                            className="font-sans text-zinc-400 shrink-0"
                          />
                        </div>
                        <div className="flex items-center gap-2 mt-1">
                          <div
                            className="flex-1 h-1 rounded-full overflow-hidden"
                            style={{ backgroundColor: "var(--track-bg)" }}
                          >
                            <div
                              className="h-full w-full rounded-full origin-left transition-transform duration-200 ease-out will-change-transform"
                              style={{
                                transform: `scaleX(${Math.max(0.02, wPct / 100)})`,
                                backgroundColor: hex,
                              }}
                            />
                          </div>
                          <AnimatedNumber
                            value={ext.file_count}
                            format={(n) => formatNumber(Math.round(n))}
                            className="text-[10.5px] text-zinc-500 font-sans"
                          />
                        </div>
                      </button>
                    );
                  })}
                </div>
              </section>
            </div>

            {/* Horizontal Splitter */}
            <div
              onMouseDown={startHorizDrag}
              className="h-1 shrink-0 bg-white/[0.06] hover:bg-sky-400/50 transition-colors cursor-row-resize"
            />

            {/* BOTTOM HALF: WebGL2 Treemap */}
            <section className="flex-1 min-h-[140px] flex flex-col">
              <div className="h-9 shrink-0 flex items-center justify-between px-4 bg-[#0f0f12] border-b border-white/[0.06] text-[11.5px] font-medium text-zinc-500 select-none">
                <div className="flex items-center gap-3 min-w-0">
                  <span className="text-zinc-300">{t("treemap.title")}</span>
                  <span className="text-[11px] font-normal text-zinc-500 truncate">
                    {t("treemap.hint")}
                  </span>
                </div>
                <div className="flex items-center gap-3 shrink-0">
                  <DepthSlider
                    label={t("treemap.depth")}
                    value={treemapDepth}
                    min={2}
                    max={8}
                    onChange={setTreemapDepth}
                  />
                  {rootId !== 0 && (
                    <button
                      type="button"
                      onClick={() => setRootId(0)}
                      className="text-[11px] font-medium text-zinc-300 hover:text-white transition-colors cursor-pointer"
                    >
                      {t("treemap.zoomOut")}
                    </button>
                  )}
                </div>
              </div>
              <div className="flex-1 min-h-0">
                <TreemapWebGL
                  hasScan={Boolean(summary)}
                  scanVersion={scanVersion}
                  rootId={rootId}
                  selectedId={selectedId}
                  extFilter={extFilter}
                  maxDepth={treemapDepth}
                  onSelect={(id) => {
                    setSelectedId(id);
                    const idx = entries.findIndex((e) => e.id === id);
                    if (idx >= 0) {
                      rowVirtualizer.scrollToIndex(idx, { align: "center" });
                    }
                  }}
                  onZoom={(id) => {
                    setRootId(id);
                    setSearchQuery("");
                    setQuickFilter("all");
                  }}
                  onContextMenu={(e, nodeId) => {
                    void invoke<EntryDto>("get_node_info", { nodeId })
                      .then((info) => {
                        const baseName = info.name.split(/[/\\]/).filter(Boolean).pop() || info.name;
                        openEntryContextMenu(e, { ...info, name: baseName });
                      })
                      .catch(() => {});
                  }}
                  onDimensionsChange={(w, h) => setTreemapSize({ w, h })}
                />
              </div>
            </section>
          </div>
        )}

        {activeTab === "duplicates" && (
          <DuplicatesView hasScan={Boolean(summary)} onRequestClean={requestClean} />
        )}
        {activeTab === "caches" && (
          <DevCachesView hasScan={Boolean(summary)} onRequestClean={requestClean} />
        )}
        {activeTab === "ghost" && <GhostSpaceView ghost={summary?.ghost ?? null} />}
        {activeTab === "history" && <HistoryView />}
        {activeTab === "settings" && (
          <SettingsView theme={theme} onThemeChange={setTheme} />
        )}
      </main>

      <CleanPreviewModal
        open={cleanOpen}
        plan={cleanPlan}
        busy={cleanBusy}
        onClose={() => setCleanOpen(false)}
        onConfirm={(mode) => void executeCleanConfirmed(mode)}
      />
      <ContextMenu menu={contextMenu} onClose={() => setContextMenu(null)} />
      <UpdateModal
        open={updateModalOpen}
        info={updateInfo}
        onClose={() => setUpdateModalOpen(false)}
      />
          </motion.div>
        )}
      </div>
    </LayoutGroup>
  );
}

export default App;
