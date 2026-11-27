//! Détection du processus du jeu et passage en priorité haute.

use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

pub const GAME_EXE: &str = "eurotrucks2";

/// Attend que le jeu démarre et renvoie son PID.
pub fn wait_for_game(timeout: Duration) -> Option<u32> {
    let mut sys = System::new().ok()?;
    let start = Instant::now();
    loop {
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        for (pid, p) in sys.processes() {
            let name = p.name().to_string_lossy().to_lowercase();
            if name.starts_with(GAME_EXE) {
                return Some(pid.as_u32());
            }
        }
        if start.elapsed() > timeout {
            return None;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(windows)]
pub fn set_high_priority(pid: u32) -> anyhow::Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, SetPriorityClass, HIGH_PRIORITY_CLASS, PROCESS_SET_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if h.is_null() {
            anyhow::bail!("impossible d'ouvrir le processus {pid} (lance l'outil en administrateur ?)");
        }
        let ok = SetPriorityClass(h, HIGH_PRIORITY_CLASS);
        CloseHandle(h);
        if ok == 0 {
            anyhow::bail!("SetPriorityClass a échoué");
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_high_priority(_pid: u32) -> anyhow::Result<()> {
    anyhow::bail!("priorité haute disponible uniquement sous Windows")
}

/// Lance le jeu via Steam.
pub fn launch_via_steam() -> anyhow::Result<()> {
    let url = "steam://rungameid/227300";
    #[cfg(windows)]
    std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn()?;
    #[cfg(not(windows))]
    std::process::Command::new("xdg-open").arg(url).spawn()?;
    Ok(())
}
