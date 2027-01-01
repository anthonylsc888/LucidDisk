#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const TASK_NAME: &str = "LucidDiskElevated";

fn default_install_dir() -> PathBuf {
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Program Files"));
    pf.join("LucidDisk")
}

#[tauri::command]
fn get_default_install_dir() -> String {
    default_install_dir().to_string_lossy().to_string()
}

#[tauri::command]
fn is_update_mode() -> bool {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--update") {
        return true;
    }
    default_install_dir().join("LucidDisk.exe").exists()
}

#[tauri::command]
fn install_luciddisk(
    install_dir: String,
    create_elevated_task: bool,
    create_desktop_shortcut: bool,
    register_context_menu: bool,
) -> Result<String, String> {
    let dest = PathBuf::from(&install_dir);
    fs::create_dir_all(&dest).map_err(|e| format!("Failed to create folder: {e}"))?;

    let mut tk = Command::new("taskkill");
    tk.args(["/F", "/IM", "LucidDisk.exe"]);
    #[cfg(windows)]
    tk.creation_flags(0x0800_0000);
    let _ = tk.status();
    std::thread::sleep(std::time::Duration::from_millis(450));

    let exe_target = dest.join("LucidDisk.exe");
    #[cfg(has_payload)]
    {
        const PAYLOAD: &[u8] = include_bytes!("../payload/LucidDisk.exe");
        fs::write(&exe_target, PAYLOAD)
            .map_err(|e| format!("Failed to extract LucidDisk.exe: {e}"))?;
    }
    #[cfg(not(has_payload))]
    {
        if let Ok(cur) = std::env::current_exe() {
            if let Some(dir) = cur.parent() {
                let bundled = dir.join("LucidDisk.exe");
                if bundled.exists() && bundled != exe_target {
                    fs::copy(&bundled, &exe_target)
                        .map_err(|e| format!("Failed to copy LucidDisk.exe: {e}"))?;
                }
            }
        }
    }

    if create_elevated_task && exe_target.exists() {
        let mut cmd = Command::new("schtasks");
        cmd.args([
            "/Create",
            "/F",
            "/TN",
            TASK_NAME,
            "/SC",
            "ONCE",
            "/SD",
            "01/01/2099",
            "/ST",
            "00:00",
            "/RL",
            "HIGHEST",
            "/TR",
            &format!("\"{}\"", exe_target.to_string_lossy()),
        ]);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let status = cmd
            .status()
            .map_err(|e| format!("Failed to create scheduled task: {e}"))?;
        if !status.success() {
            return Err("Scheduled task creation returned non-zero status".into());
        }
    }

    if create_desktop_shortcut {
        let (target_cmd, args) = if create_elevated_task {
            let vbs_path = dest.join("launch-luciddisk.vbs");
            let vbs = format!(
                "CreateObject(\"WScript.Shell\").Run \"schtasks.exe /Run /TN {TASK_NAME}\", 0, False\r\n"
            );
            let _ = fs::write(&vbs_path, vbs);
            (
                "wscript.exe".to_string(),
                format!("//B //Nologo \"{}\"", vbs_path.to_string_lossy()),
            )
        } else {
            (exe_target.to_string_lossy().to_string(), String::new())
        };
        let ps = format!(
            "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut([Environment]::GetFolderPath('Desktop') + '\\LucidDisk.lnk'); $s.TargetPath = '{target_cmd}'; $s.Arguments = '{}'; $s.IconLocation = '{}'; $s.Save();",
            args.replace('\'', "''"),
            exe_target.to_string_lossy().replace('\'', "''")
        );
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps]);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let _ = cmd.status();
    }

    if register_context_menu && exe_target.exists() {
        let exe_str = exe_target.to_string_lossy().to_string();
        for key in [
            "HKCU\\Software\\Classes\\Directory\\shell\\LucidDisk",
            "HKCU\\Software\\Classes\\Drive\\shell\\LucidDisk",
        ] {
            let mut c1 = Command::new("reg");
            c1.args(["add", key, "/ve", "/d", "Analyze with LucidDisk", "/f"]);
            #[cfg(windows)]
            c1.creation_flags(0x0800_0000);
            let _ = c1.status();

            let mut c2 = Command::new("reg");
            c2.args(["add", key, "/v", "Icon", "/d", &exe_str, "/f"]);
            #[cfg(windows)]
            c2.creation_flags(0x0800_0000);
            let _ = c2.status();

            let cmd_key = format!("{key}\\command");
            let cmd_val = format!("\"{exe_str}\" --path \"%1\"");
            let mut c3 = Command::new("reg");
            c3.args(["add", &cmd_key, "/ve", "/d", &cmd_val, "/f"]);
            #[cfg(windows)]
            c3.creation_flags(0x0800_0000);
            let _ = c3.status();
        }
    }

    Ok(dest.to_string_lossy().to_string())
}

#[tauri::command]
fn launch_luciddisk(install_dir: String, use_elevated_task: bool) {
    if use_elevated_task {
        let mut cmd = Command::new("schtasks");
        cmd.args(["/Run", "/TN", TASK_NAME]);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        if cmd.spawn().is_ok() {
            return;
        }
    }
    let exe = PathBuf::from(install_dir).join("LucidDisk.exe");
    if exe.exists() {
        let _ = Command::new(exe).spawn();
    }
}

#[tauri::command]
fn close_installer(app: tauri::AppHandle) {
    app.exit(0);
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            get_default_install_dir,
            is_update_mode,
            install_luciddisk,
            launch_luciddisk,
            close_installer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running LucidDisk Setup");
}
