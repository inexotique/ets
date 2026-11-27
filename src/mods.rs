//! Découverte des mods, des mods actifs du profil et de la dernière sauvegarde.

use crate::paths::GamePaths;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use walkdir::WalkDir;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModSource {
    Local,
    Workshop(u64),
}

#[derive(Debug, Clone)]
pub struct ModEntry {
    pub name: String,
    pub source: ModSource,
    /// Fichier .scs/.zip ou dossier (mod décompressé / dossier workshop)
    pub path: PathBuf,
    pub size: u64,
}

impl ModEntry {
    pub fn files(&self) -> Vec<(PathBuf, u64)> {
        files_in(&self.path)
    }
}

/// Liste récursive des fichiers (ou le fichier lui-même) avec leur taille.
pub fn files_in(path: &Path) -> Vec<(PathBuf, u64)> {
    if path.is_file() {
        let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        return vec![(path.to_path_buf(), size)];
    }
    WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            (e.into_path(), size)
        })
        .collect()
}

fn total_size(path: &Path) -> u64 {
    files_in(path).iter().map(|(_, s)| s).sum()
}

/// Tous les mods installés (dossier `mod` + Workshop).
pub fn discover_all(paths: &GamePaths) -> Vec<ModEntry> {
    let mut out = Vec::new();

    if let Ok(rd) = fs::read_dir(paths.mod_dir()) {
        for e in rd.filter_map(Result::ok) {
            let p = e.path();
            let is_archive = p
                .extension()
                .map(|x| x.eq_ignore_ascii_case("scs") || x.eq_ignore_ascii_case("zip"))
                .unwrap_or(false);
            if is_archive || p.is_dir() {
                let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                out.push(ModEntry { name, source: ModSource::Local, size: total_size(&p), path: p });
            }
        }
    }

    for ws in &paths.workshop_dirs {
        if let Ok(rd) = fs::read_dir(ws) {
            for e in rd.filter_map(Result::ok) {
                let p = e.path();
                if let Some(id) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.parse::<u64>().ok()) {
                    if p.is_dir() {
                        out.push(ModEntry {
                            name: format!("workshop {id}"),
                            source: ModSource::Workshop(id),
                            size: total_size(&p),
                            path: p,
                        });
                    }
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct Profile {
    pub dir: PathBuf,
    pub display_name: String,
    pub last_used: SystemTime,
}

/// Les dossiers de profil sont le nom du profil encodé en hexadécimal.
fn decode_profile_name(dir_name: &str) -> String {
    if dir_name.len() % 2 == 0 {
        let bytes: Option<Vec<u8>> = (0..dir_name.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&dir_name[i..i + 2], 16).ok())
            .collect();
        if let Some(b) = bytes {
            if let Ok(s) = String::from_utf8(b) {
                return s;
            }
        }
    }
    dir_name.to_string()
}

fn mtime(p: &Path) -> SystemTime {
    fs::metadata(p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH)
}

pub fn list_profiles(paths: &GamePaths) -> Vec<Profile> {
    let mut out = Vec::new();
    for sub in ["profiles", "steam_profiles"] {
        if let Ok(rd) = fs::read_dir(paths.docs.join(sub)) {
            for e in rd.filter_map(Result::ok) {
                let dir = e.path();
                let profile_sii = dir.join("profile.sii");
                if profile_sii.exists() {
                    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    // dernière activité = sauvegarde la plus récente, sinon profile.sii
                    let last_used = latest_save(&dir).map(|s| mtime(&s)).unwrap_or_else(|| mtime(&profile_sii));
                    out.push(Profile { display_name: decode_profile_name(&name), dir, last_used });
                }
            }
        }
    }
    out.sort_by(|a, b| b.last_used.cmp(&a.last_used));
    out
}

/// Choisit le profil : celui demandé (recherche par nom) ou le plus récemment utilisé.
pub fn pick_profile(paths: &GamePaths, wanted: Option<&str>) -> Option<Profile> {
    let profiles = list_profiles(paths);
    match wanted {
        Some(w) => {
            let w = w.to_lowercase();
            profiles.into_iter().find(|p| p.display_name.to_lowercase().contains(&w))
        }
        None => profiles.into_iter().next(),
    }
}

/// Dossier de la sauvegarde la plus récente (celle que charge « Continuer »).
pub fn latest_save(profile_dir: &Path) -> Option<PathBuf> {
    fs::read_dir(profile_dir.join("save"))
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("game.sii").exists())
        .max_by_key(|p| mtime(&p.join("game.sii")))
}

pub enum ActiveMods {
    /// Noms internes dans l'ordre du profil
    Parsed(Vec<String>),
    /// profile.sii binaire ou chiffré : illisible sans décryptage
    Unreadable(&'static str),
}

pub fn read_active_mods(profile: &Profile) -> ActiveMods {
    let data = match fs::read(profile.dir.join("profile.sii")) {
        Ok(d) => d,
        Err(_) => return ActiveMods::Unreadable("profile.sii introuvable"),
    };
    if data.starts_with(b"ScsC") {
        return ActiveMods::Unreadable("profile.sii chiffré");
    }
    if data.starts_with(b"BSII") {
        return ActiveMods::Unreadable("profile.sii binaire");
    }
    let text = String::from_utf8_lossy(&data);
    ActiveMods::Parsed(parse_active_mods(&text))
}

fn parse_active_mods(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("active_mods["))
        .filter_map(|l| {
            let v = l.split_once(':')?.1.trim().trim_matches('"');
            Some(v.split('|').next()?.trim().to_string())
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// `mod_workshop_package.00000000A1B2C3D4` -> id Workshop
fn workshop_id(internal: &str) -> Option<u64> {
    let hex = internal.strip_prefix("mod_workshop_package.")?;
    u64::from_str_radix(hex, 16).ok()
}

/// Fait correspondre les noms du profil avec les mods installés.
/// Renvoie (mods trouvés, noms introuvables).
pub fn resolve_active(all: &[ModEntry], names: &[String]) -> (Vec<ModEntry>, Vec<String>) {
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for n in names {
        let hit = match workshop_id(n) {
            Some(id) => all.iter().find(|m| m.source == ModSource::Workshop(id)),
            None => all.iter().find(|m| m.source == ModSource::Local && m.name.eq_ignore_ascii_case(n)),
        };
        match hit {
            Some(m) => found.push(m.clone()),
            None => missing.push(n.clone()),
        }
    }
    (found, missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_active_mods() {
        let sii = r#"SiiNunit
{
user_profile : _nameless.1 {
 active_mods: 2
 active_mods[0]: "mod_workshop_package.00000000A1B2C3D4|Realistic Physics"
 active_mods[1]: "promods-def-v270|ProMods Definition"
 customization: 0
}
}"#;
        let m = parse_active_mods(sii);
        assert_eq!(m, vec!["mod_workshop_package.00000000A1B2C3D4", "promods-def-v270"]);
        assert_eq!(workshop_id(&m[0]), Some(0xA1B2C3D4));
        assert_eq!(workshop_id(&m[1]), None);
    }

    #[test]
    fn decodes_profile_dir() {
        assert_eq!(decode_profile_name("447269766572"), "Driver");
        assert_eq!(decode_profile_name("zz"), "zz");
    }
}
