import { invoke } from "@tauri-apps/api/core";
import { File, Folder } from "lucide-react";

export function iconKeyForEntry(name: string, isDir: boolean): string {
  if (isDir) return "__dir__";
  const lower = name.toLowerCase();
  const dot = lower.lastIndexOf(".");
  if (dot <= 0 || dot === lower.length - 1) return "__file__";
  return lower.slice(dot + 1);
}

const iconCache = new Map<string, string>();
let inflight = new Set<string>();

export async function prefetchShellIcons(
  entries: { name: string; is_dir: boolean }[]
): Promise<Map<string, string>> {
  const needed = new Set<string>(["__dir__", "__file__"]);
  for (const e of entries) {
    const k = iconKeyForEntry(e.name, e.is_dir);
    if (!iconCache.has(k) && !inflight.has(k)) {
      needed.add(k);
    }
  }
  const missing = [...needed].filter((k) => !iconCache.has(k) && !inflight.has(k));
  if (missing.length > 0) {
    for (const k of missing) inflight.add(k);
    try {
      const fetched = await invoke<Record<string, string>>("get_shell_icons", {
        keys: missing,
      });
      for (const [k, url] of Object.entries(fetched)) {
        iconCache.set(k, url);
      }
    } catch {
      // Fallback gracefully to Lucide icons.
    } finally {
      for (const k of missing) inflight.delete(k);
    }
  }
  return new Map(iconCache);
}

interface FileIconProps {
  name: string;
  isDir: boolean;
  icons?: Map<string, string>;
  className?: string;
}

export function FileIcon({
  name,
  isDir,
  icons,
  className = "w-4 h-4 shrink-0",
}: FileIconProps) {
  const key = iconKeyForEntry(name, isDir);
  const dataUrl = icons?.get(key) ?? iconCache.get(key);

  if (dataUrl) {
    return (
      <img
        src={dataUrl}
        alt=""
        draggable={false}
        decoding="async"
        className={`${className} object-contain pointer-events-none select-none`}
      />
    );
  }

  if (isDir) {
    return <Folder className={`${className} text-amber-300/90 fill-amber-300/15`} />;
  }
  return <File className={`${className} text-zinc-500`} />;
}
