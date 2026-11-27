//! Repack des mods locaux en ZIP « stocké » (sans compression).
//! Le jeu n'a plus à décompresser les fichiers au chargement : plus de place
//! sur le disque, mais moins de travail CPU pendant le chargement.

use crate::prewarm::human;
use anyhow::{bail, Context, Result};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Debug)]
pub struct ArchiveInfo {
    pub entries: usize,
    pub compressed_entries: usize,
    pub size_on_disk: u64,
    pub uncompressed_size: u64,
}

pub enum Inspect {
    /// ZIP lisible
    Zip(ArchiveInfo),
    /// Format HashFS de SCS (archives officielles / certains mods) : on n'y touche pas
    HashFs,
    /// ZIP volontairement abîmé (mod « protégé ») ou autre format
    Other(String),
}

pub fn inspect(path: &Path) -> Inspect {
    let mut magic = [0u8; 4];
    match File::open(path).and_then(|mut f| f.read_exact(&mut magic)) {
        Ok(()) => {}
        Err(e) => return Inspect::Other(e.to_string()),
    }
    if &magic == b"SCS#" {
        return Inspect::HashFs;
    }
    if &magic != b"PK\x03\x04" {
        return Inspect::Other("format inconnu".into());
    }
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) => return Inspect::Other(e.to_string()),
    };
    let mut zip = match ZipArchive::new(BufReader::new(file)) {
        Ok(z) => z,
        Err(e) => return Inspect::Other(format!("zip illisible (mod protégé ?) : {e}")),
    };
    let mut info = ArchiveInfo {
        entries: zip.len(),
        compressed_entries: 0,
        size_on_disk: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        uncompressed_size: 0,
    };
    for i in 0..zip.len() {
        match zip.by_index_raw(i) {
            Ok(f) => {
                if f.compression() != CompressionMethod::Stored {
                    info.compressed_entries += 1;
                }
                info.uncompressed_size += f.size();
            }
            Err(e) => return Inspect::Other(format!("entrée illisible : {e}")),
        }
    }
    Inspect::Zip(info)
}

/// Réécrit `path` sans compression. L'original part dans `backup_dir`.
pub fn repack(path: &Path, backup_dir: &Path) -> Result<()> {
    let file_name = path.file_name().context("nom de fichier invalide")?;
    let tmp: PathBuf = path.with_extension("ets2turbo-tmp");

    {
        let mut src = ZipArchive::new(BufReader::new(File::open(path)?))?;
        let mut dst = ZipWriter::new(BufWriter::with_capacity(8 << 20, File::create(&tmp)?));
        for i in 0..src.len() {
            let entry = src.by_index(i)?;
            let name = entry.name()?.into_owned();
            if entry.is_dir() {
                dst.add_directory(name, SimpleFileOptions::default())?;
                continue;
            }
            if entry.compression() == CompressionMethod::Stored {
                dst.raw_copy_file(entry)?;
                continue;
            }
            let opts = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .large_file(entry.size() >= u32::MAX as u64);
            dst.start_file(name, opts)?;
            let mut entry = entry;
            std::io::copy(&mut entry, &mut dst)?;
        }
        dst.finish()?;
    }

    // Vérification avant de remplacer quoi que ce soit
    let check = ZipArchive::new(BufReader::new(File::open(&tmp)?));
    let original_len = ZipArchive::new(BufReader::new(File::open(path)?))?.len();
    match check {
        Ok(z) if z.len() == original_len => {}
        _ => {
            let _ = fs::remove_file(&tmp);
            bail!("vérification échouée, original conservé");
        }
    }

    fs::create_dir_all(backup_dir)?;
    let backup = backup_dir.join(file_name);
    if backup.exists() {
        // une sauvegarde existe déjà (repack précédent) : on garde la plus ancienne
        fs::remove_file(path)?;
    } else {
        move_file(path, &backup)?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn move_file(from: &Path, to: &Path) -> Result<()> {
    if fs::rename(from, to).is_err() {
        fs::copy(from, to)?;
        fs::remove_file(from)?;
    }
    Ok(())
}

/// Remet les originaux en place.
pub fn restore(backup_dir: &Path, mod_dir: &Path) -> Result<usize> {
    let mut n = 0;
    let Ok(rd) = fs::read_dir(backup_dir) else { return Ok(0) };
    for e in rd.filter_map(|e| e.ok()) {
        let p = e.path();
        if p.is_file() {
            let target = mod_dir.join(e.file_name());
            if target.exists() {
                fs::remove_file(&target)?;
            }
            move_file(&p, &target)?;
            println!("  restauré : {}", e.file_name().to_string_lossy());
            n += 1;
        }
    }
    Ok(n)
}

pub fn describe(info: &ArchiveInfo) -> String {
    format!(
        "{}/{} fichiers compressés, {} -> {} une fois décompressé",
        info.compressed_entries,
        info.entries,
        human(info.size_on_disk),
        human(info.uncompressed_size)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn repack_roundtrip() {
        let dir = std::env::temp_dir().join(format!("ets2turbo-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.scs");
        {
            let mut w = ZipWriter::new(File::create(&path).unwrap());
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            w.add_directory("def/", SimpleFileOptions::default()).unwrap();
            w.start_file("def/truck.sii", opts).unwrap();
            w.write_all(&b"SiiNunit { }\n".repeat(1000)).unwrap();
            w.start_file("manifest.sii", SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
            w.write_all(b"SiiNunit { mod_package: .package_name { } }").unwrap();
            w.finish().unwrap();
        }
        let Inspect::Zip(before) = inspect(&path) else { panic!() };
        assert_eq!(before.compressed_entries, 1);

        let backup = dir.join("backup");
        repack(&path, &backup).unwrap();

        let Inspect::Zip(after) = inspect(&path) else { panic!() };
        assert_eq!(after.compressed_entries, 0);
        assert_eq!(after.entries, before.entries);
        let mut z = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut s = String::new();
        z.by_name("def/truck.sii").unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "SiiNunit { }\n".repeat(1000));
        assert!(backup.join("test.scs").exists());

        assert_eq!(restore(&backup, &dir).unwrap(), 1);
        let Inspect::Zip(restored) = inspect(&path) else { panic!() };
        assert_eq!(restored.compressed_entries, 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
