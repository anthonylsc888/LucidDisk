import { getCurrentWindow } from "@tauri-apps/api/window";
import { motion } from "framer-motion";
import {
  ArrowDownCircle,
  Copy,
  Ghost,
  HardDrive,
  History,
  Minus,
  Settings,
  Sparkles,
  Square,
  X,
} from "lucide-react";
import { useI18n } from "../lib/i18n";
import type { AppTab } from "../types";
import { LucidLogo } from "./LucidLogo";

interface TitlebarProps {
  activeTab: AppTab;
  onTabChange: (tab: AppTab) => void;
  updateAvailable?: boolean;
  onOpenUpdate?: () => void;
}

export function Titlebar({ activeTab, onTabChange, updateAvailable, onOpenUpdate }: TitlebarProps) {
  const { t } = useI18n();
  const win = getCurrentWindow();

  const tabs: { id: AppTab; label: string; icon: React.ReactNode }[] = [
    { id: "explorer", label: t("nav.explorer"), icon: <HardDrive className="w-3.5 h-3.5" /> },
    { id: "duplicates", label: t("nav.duplicates"), icon: <Copy className="w-3.5 h-3.5" /> },
    { id: "caches", label: t("nav.caches"), icon: <Sparkles className="w-3.5 h-3.5" /> },
    { id: "ghost", label: t("nav.ghost"), icon: <Ghost className="w-3.5 h-3.5" /> },
    { id: "history", label: t("nav.history"), icon: <History className="w-3.5 h-3.5" /> },
  ];

  return (
    <header
      data-tauri-drag-region
      className="h-10 shrink-0 flex items-center justify-between px-3 bg-[#111115] border-b border-white/[0.07] select-none"
    >
      {/* Left: Lucid vector prism icon & title (clean, no badge) */}
      <div className="flex items-center gap-2" data-tauri-drag-region>
        <motion.div
          layoutId="lucid-brand-mark"
          transition={{ type: "spring", stiffness: 260, damping: 28, mass: 0.9 }}
          className="flex items-center justify-center"
        >
          <LucidLogo className="w-[18px] h-[18px] pointer-events-none" />
        </motion.div>
        <span className="text-[12.5px] font-medium tracking-tight text-white">
          {t("app.name")}
        </span>
      </div>

      {/* Center: Navigation tabs (clean, no card wrapper, Motion sliding indicator like LucidFS) */}
      <nav className="flex items-center gap-1 h-full">
        {tabs.map((tab) => {
          const active = activeTab === tab.id;
          return (
            <button
              key={tab.id}
              type="button"
              onClick={() => onTabChange(tab.id)}
              className={`relative h-full flex items-center gap-1.5 px-2.5 text-[11.5px] font-medium transition-colors cursor-pointer ${
                active
                  ? "text-white"
                  : "text-zinc-500 hover:text-zinc-200"
              }`}
            >
              <span className="relative z-10 flex items-center gap-1.5">
                {tab.icon}
                <span>{tab.label}</span>
              </span>
              {active && (
                <motion.span
                  layoutId="titlebar-active-tab"
                  transition={{ type: "spring", stiffness: 520, damping: 38 }}
                  style={{ backgroundColor: "var(--accent)" }}
                  className="absolute left-2 right-2 bottom-0 h-[1.5px] rounded-full opacity-90"
                />
              )}
            </button>
          );
        })}
      </nav>

      {/* Right: Update indicator, Settings & Window Controls */}
      <div className="flex items-center gap-1">
        {updateAvailable && onOpenUpdate && (
          <button
            type="button"
            onClick={onOpenUpdate}
            title={t("update.title")}
            className="flex items-center gap-1 px-2 py-1 rounded-md bg-emerald-500/15 text-emerald-400 hover:bg-emerald-500/25 text-[10.5px] font-medium transition-colors cursor-pointer mr-0.5"
          >
            <ArrowDownCircle className="w-3 h-3" />
            <span>Update</span>
          </button>
        )}
        <button
          type="button"
          onClick={() => onTabChange("settings")}
          title={t("nav.settings")}
          className={`p-1.5 rounded-md transition-colors cursor-pointer ${
            activeTab === "settings"
              ? "bg-white/[0.1] text-white"
              : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
          }`}
        >
          <Settings className="w-3.5 h-3.5" />
        </button>

        <div className="w-px h-4 bg-white/[0.08] mx-1" />

        <button
          type="button"
          onClick={() => void win.minimize()}
          className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] transition-colors cursor-pointer"
          aria-label="Minimize"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          onClick={() => void win.toggleMaximize()}
          className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] transition-colors cursor-pointer"
          aria-label="Maximize"
        >
          <Square className="w-3 h-3" />
        </button>
        <button
          type="button"
          onClick={() => void win.close()}
          className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-rose-500/80 transition-colors cursor-pointer"
          aria-label="Close"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </header>
  );
}
