//! Pré-chargement : lit les fichiers à l'avance pour que Windows les garde
//! dans son cache mémoire. Quand le jeu les lira ensuite, ils viendront de la
//! RAM et non plus du disque.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct PlanItem {
    pub label: String,
    pub files: Vec<(PathBuf, u64)>,
}

pub struct Plan {
    pub files: Vec<(PathBuf, u64)>,
    pub skipped: Vec<String>,
    pub total: u64,
}

/// Construit la liste des fichiers en respectant le budget mémoire.
/// Les éléments sont pris dans l'ordre (le plus important d'abord).
pub fn build_plan(items: Vec<PlanItem>, budget: u64) -> Plan {
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let mut total = 0u64;
    for item in items {
        let size: u64 = item.files.iter().map(|(_, s)| s).sum();
        if total + size > budget {
            skipped.push(format!("{} ({})", item.label, human(size)));
            continue;
        }
        total += size;
        files.extend(item.files);
    }
    Plan { files, skipped, total }
}

fn open_sequential(path: &PathBuf) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
        opts.custom_flags(FILE_FLAG_SEQUENTIAL_SCAN);
    }
    opts.open(path)
}

fn read_file(path: &PathBuf, buf: &mut [u8], counter: &AtomicU64) -> io::Result<()> {
    let mut f = open_sequential(path)?;
    loop {
        let n = f.read(buf)?;
        if n == 0 {
            return Ok(());
        }
        counter.fetch_add(n as u64, Ordering::Relaxed);
    }
}

pub fn run(plan: &Plan, threads: usize) -> (u64, Duration) {
    let start = Instant::now();
    let read = Arc::new(AtomicU64::new(0));
    let next = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));
    // Gros fichiers d'abord : meilleure répartition entre les threads.
    let mut files = plan.files.clone();
    files.sort_by(|a, b| b.1.cmp(&a.1));
    let files = Arc::new(files);
    let total = plan.total.max(1);

    let printer = {
        let (read, done) = (read.clone(), done.clone());
        std::thread::spawn(move || {
            loop {
                let finished = done.load(Ordering::Relaxed);
                let r = read.load(Ordering::Relaxed);
                let secs = start.elapsed().as_secs_f64().max(0.001);
                print!(
                    "\r  {:>5.1}%  {} / {}  ({}/s)      ",
                    r as f64 * 100.0 / total as f64,
                    human(r),
                    human(total),
                    human((r as f64 / secs) as u64)
                );
                let _ = io::stdout().flush();
                if finished {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        })
    };

    let workers: Vec<_> = (0..threads.max(1))
        .map(|_| {
            let (files, next, read) = (files.clone(), next.clone(), read.clone());
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 4 << 20];
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((path, _)) = files.get(i) else { break };
                    if let Err(e) = read_file(path, &mut buf, &read) {
                        eprintln!("\n  ! lecture impossible {} : {e}", path.display());
                    }
                }
            })
        })
        .collect();

    for w in workers {
        let _ = w.join();
    }
    done.store(true, Ordering::Relaxed);
    let _ = printer.join();
    println!();
    (read.load(Ordering::Relaxed), start.elapsed())
}

pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["o", "Ko", "Mo", "Go", "To"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{bytes} o") } else { format!("{v:.1} {}", UNITS[u]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_respects_budget() {
        let items = vec![
            PlanItem { label: "a".into(), files: vec![("a".into(), 60)] },
            PlanItem { label: "b".into(), files: vec![("b".into(), 50)] },
            PlanItem { label: "c".into(), files: vec![("c".into(), 30)] },
        ];
        let plan = build_plan(items, 100);
        assert_eq!(plan.total, 90);
        assert_eq!(plan.skipped.len(), 1);
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human(512), "512 o");
        assert_eq!(human(1536), "1.5 Ko");
        assert_eq!(human(3 * 1024 * 1024 * 1024), "3.0 Go");
    }
}
