//! Localisation des dossiers d'ETS2 (Documents, Steam, Workshop, installation du jeu).

use std::fs;
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "227300";

#[derive(Debug, Clone)]
pub struct GamePaths {
    /// Documents\Euro Truck Simulator 2
    pub docs: PathBuf,
    /// Bibliothèques Steam (dossiers contenant `steamapps`)
    pub steam_libraries: Vec<PathBuf>,
    /// steamapps\common\Euro Truck Simulator 2
    pub game_dir: Option<PathBuf>,
    /// steamapps\workshop\content\227300
    pub workshop_dirs: Vec<PathBuf>,
}

impl GamePaths {
    pub fn detect(docs_override: Option<PathBuf>, steam_override: Option<PathBuf>) -> anyhow::Result<Self> {
        let docs = match docs_override {
            Some(p) => p,
            None => dirs::document_dir()
                .ok_or_else(|| anyhow::anyhow!("Dossier Documents introuvable, utilise --docs"))?
                .join("Euro Truck Simulator 2"),
        };
        if !docs.exists() {
            anyhow::bail!(
                "Dossier ETS2 introuvable : {} (utilise --docs pour l'indiquer)",
                docs.display()
            );
        }

        let steam_root = steam_override.or_else(steam_install_dir);
        let mut steam_libraries = Vec::new();
        if let Some(root) = &steam_root {
            steam_libraries.push(root.clone());
            let vdf = root.join("steamapps").join("libraryfolders.vdf");
            if let Ok(text) = fs::read_to_string(&vdf) {
                for lib in parse_library_folders(&text) {
                    if !steam_libraries.iter().any(|l| same_path(l, &lib)) {
                        steam_libraries.push(lib);
                    }
                }
            }
        }

        let game_dir = steam_libraries
            .iter()
            .map(|l| l.join("steamapps").join("common").join("Euro Truck Simulator 2"))
            .find(|p| p.join("base.scs").exists() || p.join("def.scs").exists());

        let workshop_dirs = steam_libraries
            .iter()
            .map(|l| l.join("steamapps").join("workshop").join("content").join(APP_ID))
            .filter(|p| p.is_dir())
            .collect();

        Ok(Self { docs, steam_libraries, game_dir, workshop_dirs })
    }

    pub fn mod_dir(&self) -> PathBuf {
        self.docs.join("mod")
    }

    /// Dossier de sauvegarde des mods originaux (HORS du dossier `mod`
    /// sinon le jeu chargerait les deux versions).
    pub fn backup_dir(&self) -> PathBuf {
        self.docs.join("mod_backup_ets2turbo")
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// Extrait les chemins `"path"  "D:\\SteamLibrary"` de libraryfolders.vdf
fn parse_library_folders(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('"').collect();
            // ligne de la forme: <tab>"path"<tab><tab>"D:\\SteamLibrary"
            if parts.len() >= 4 && parts[1].eq_ignore_ascii_case("path") {
                Some(PathBuf::from(parts[3].replace("\\\\", "\\")))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(windows)]
fn steam_install_dir() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let key = wide("Software\\Valve\\Steam");
    let val = wide("SteamPath");
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
        )
    };
    if rc == 0 {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
        if p.exists() {
            return Some(p);
        }
    }
    [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
}

#[cfg(not(windows))]
fn steam_install_dir() -> Option<PathBuf> {
    // Steam/Proton sous Linux
    let home = dirs::home_dir()?;
    [".steam/steam", ".local/share/Steam"]
        .iter()
        .map(|p| home.join(p))
        .find(|p| p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vdf_parsing() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}";
        let libs = parse_library_folders(vdf);
        assert_eq!(libs, vec![PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"D:\SteamLibrary")]);
    }
}
