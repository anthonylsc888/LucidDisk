import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Check, X } from "lucide-react";
import React, { useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import "./index.css";

function InstallerApp() {
  const [dir, setDir] = useState("C:\\Program Files\\LucidDisk");
  const [elevatedTask, setElevatedTask] = useState(true);
  const [desktopShortcut, setDesktopShortcut] = useState(true);
  const [contextMenu, setContextMenu] = useState(true);
  const [launchAfter, setLaunchAfter] = useState(true);
  const [isUpdate, setIsUpdate] = useState(false);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    void invoke<string>("get_default_install_dir").then(setDir).catch(() => {});
    void invoke<boolean>("is_update_mode").then(setIsUpdate).catch(() => {});
  }, []);

  const install = async () => {
    setBusy(true);
    setErr(null);
    try {
      await invoke("install_luciddisk", {
        installDir: dir,
        createElevatedTask: elevatedTask,
        createDesktopShortcut: desktopShortcut,
        registerContextMenu: contextMenu,
      });
      setDone(true);
    } catch (e) {
      setErr(String(e));
    } finally {
      setBusy(false);
    }
  };

  const win = getCurrentWindow();

  return (
    <div className="h-screen w-screen flex flex-col bg-[#0f0f12] text-zinc-100 border border-white/10">
      <div
        data-tauri-drag-region
        className="h-10 px-4 flex items-center justify-between border-b border-white/[0.07] bg-[#111115]"
      >
        <div className="flex items-center gap-2" data-tauri-drag-region>
          <img src="/lucid-icon.png" alt="LucidDisk" className="w-4 h-4 rounded" />
          <span className="text-xs font-semibold text-white">LucidDisk Setup</span>
        </div>
        <button
          type="button"
          onClick={() => void invoke("close_installer").catch(() => void win.close())}
          className="p-1 rounded text-zinc-400 hover:text-white hover:bg-rose-500/80 cursor-pointer"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

      <div className="flex-1 p-6 flex flex-col justify-between">
        <div className="space-y-4">
          <div className="flex items-center gap-3">
            <img src="/lucid-icon.png" alt="LucidDisk" className="w-11 h-11 rounded-xl" />
            <div>
              <h1 className="text-base font-semibold text-white">
                {isUpdate ? "Update LucidDisk" : "Install LucidDisk"}
              </h1>
              <p className="text-xs text-zinc-400">
                Next-gen disk space analyzer powered by Rust, MFT &amp; WebGL2
              </p>
            </div>
          </div>

          <div className="space-y-1.5">
            <label className="text-[11px] text-zinc-400">Install directory</label>
            <input
              value={dir}
              onChange={(e) => setDir(e.target.value)}
              className="w-full px-3 py-2 rounded-xl bg-white/[0.04] border border-white/10 text-xs font-mono text-white outline-none focus:border-white/25"
            />
          </div>

          <div className="space-y-2.5 pt-2 text-xs">
            <label className="flex items-center gap-2.5 px-1 text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={elevatedTask}
                onChange={(e) => setElevatedTask(e.target.checked)}
              />
              <span>Launch as Administrator without prompt</span>
            </label>

            <label className="flex items-center gap-2.5 px-1 text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={desktopShortcut}
                onChange={(e) => setDesktopShortcut(e.target.checked)}
              />
              <span>Create desktop shortcut</span>
            </label>

            <label className="flex items-center gap-2.5 px-1 text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={contextMenu}
                onChange={(e) => setContextMenu(e.target.checked)}
              />
              <span>Add &quot;Analyze with LucidDisk&quot; to Explorer menu</span>
            </label>
          </div>

          {err && (
            <div className="p-2.5 rounded-lg bg-rose-500/10 border border-rose-500/20 text-[11px] text-rose-300">
              {err}
            </div>
          )}
        </div>

        <div className="flex items-center justify-between gap-2 pt-3 border-t border-white/[0.07]">
          {done ? (
            <>
              <label className="flex items-center gap-2 text-xs text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={launchAfter}
                  onChange={(e) => setLaunchAfter(e.target.checked)}
                />
                <span>Launch LucidDisk</span>
              </label>
              <button
                type="button"
                onClick={async () => {
                  if (launchAfter) {
                    await invoke("launch_luciddisk", {
                      installDir: dir,
                      useElevatedTask: elevatedTask,
                    }).catch(() => {});
                  }
                  void invoke("close_installer").catch(() => void win.close());
                }}
                className="flex items-center gap-1.5 px-4 py-2 rounded-xl bg-emerald-500 text-black text-xs font-semibold cursor-pointer"
              >
                <Check className="w-3.5 h-3.5" />
                Done
              </button>
            </>
          ) : (
            <button
              type="button"
              disabled={busy}
              onClick={() => void install()}
              className="ml-auto px-5 py-2 rounded-xl bg-white text-[#0f0f12] text-xs font-semibold hover:opacity-90 disabled:opacity-40 cursor-pointer"
            >
              {busy ? (isUpdate ? "Updating..." : "Installing...") : (isUpdate ? "Update LucidDisk" : "Install LucidDisk")}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <InstallerApp />
  </React.StrictMode>
);
