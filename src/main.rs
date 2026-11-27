//! ets2-turbo : accélère le chargement d'Euro Truck Simulator 2 après « Continuer ».

mod boost;
mod mods;
mod paths;
mod prewarm;
mod repack;

use anyhow::Result;
use clap::{Args, Parser, Subcommand};
use mods::{ActiveMods, ModEntry, ModSource};
use paths::GamePaths;
use prewarm::{human, PlanItem};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "ets2-turbo", version, about = "Accélère le chargement d'ETS2 malgré les mods")]
struct Cli {
    /// Dossier Documents\Euro Truck Simulator 2 (détecté automatiquement)
    #[arg(long, global = true)]
    docs: Option<PathBuf>,
    /// Dossier d'installation de Steam (détecté automatiquement)
    #[arg(long, global = true)]
    steam: Option<PathBuf>,
    /// Nom (ou partie du nom) du profil à utiliser. Par défaut : le plus récent
    #[arg(long, global = true)]
    profil: Option<String>,

    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Analyse ta config et tes mods, donne des conseils
    #[command(alias = "analyze")]
    Analyse,
    /// Pré-charge les mods actifs + la sauvegarde + le jeu de base en RAM
    #[command(alias = "prewarm")]
    Precharger(PrewarmOpts),
    /// Pré-charge, lance le jeu via Steam puis le passe en priorité haute (par défaut)
    #[command(alias = "launch")]
    Lancer {
        #[command(flatten)]
        opts: PrewarmOpts,
        /// Lance le jeu tout de suite et pré-charge pendant que tu es dans le menu
        #[arg(long)]
        parallele: bool,
    },
    /// Attend que le jeu tourne et le passe en priorité CPU haute
    Boost,
    /// Réécrit tes mods locaux sans compression (sauvegarde des originaux)
    Repack {
        /// Applique vraiment le repack (sinon simple simulation)
        #[arg(long)]
        appliquer: bool,
    },
    /// Remet les mods originaux sauvegardés par `repack`
    #[command(alias = "restore")]
    Restaurer,
}

#[derive(Args, Clone, Default)]
struct PrewarmOpts {
    /// Mémoire max à utiliser pour le cache, en Go (défaut : 75 % de la RAM libre)
    #[arg(long)]
    budget_go: Option<f64>,
    /// Nombre de lectures en parallèle (défaut : 4, ou 1 avec --hdd)
    #[arg(long)]
    threads: Option<usize>,
    /// Le jeu/les mods sont sur un disque dur mécanique (lecture séquentielle)
    #[arg(long)]
    hdd: bool,
    /// Pré-charge TOUS les mods installés, pas seulement ceux du profil
    #[arg(long)]
    tous: bool,
    /// Ne pas pré-charger les archives du jeu de base (base.scs, def.scs, DLC…)
    #[arg(long)]
    sans_base: bool,
}

fn main() {
    let cli = Cli::parse();
    let double_click = cli.cmd.is_none();
    if let Err(e) = run(cli) {
        eprintln!("\nErreur : {e:#}");
    }
    if double_click {
        println!("\nAppuie sur Entrée pour fermer…");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
}

fn run(cli: Cli) -> Result<()> {
    let paths = GamePaths::detect(cli.docs.clone(), cli.steam.clone())?;
    let profil = cli.profil.as_deref();
    match cli.cmd.unwrap_or(Cmd::Lancer { opts: PrewarmOpts::default(), parallele: false }) {
        Cmd::Analyse => analyse(&paths, profil),
        Cmd::Precharger(o) => precharger(&paths, profil, &o),
        Cmd::Lancer { opts, parallele } => lancer(&paths, profil, &opts, parallele),
        Cmd::Boost => boost_game(Duration::from_secs(600)),
        Cmd::Repack { appliquer } => repack_mods(&paths, appliquer),
        Cmd::Restaurer => {
            let n = repack::restore(&paths.backup_dir(), &paths.mod_dir())?;
            println!("{n} mod(s) restauré(s).");
            Ok(())
        }
    }
}

struct Selection {
    profile: Option<mods::Profile>,
    mods: Vec<ModEntry>,
    missing: Vec<String>,
    note: Option<String>,
}

fn select_mods(paths: &GamePaths, profil: Option<&str>, force_all: bool) -> Selection {
    let all = mods::discover_all(paths);
    let profile = mods::pick_profile(paths, profil);
    if force_all {
        return Selection { profile, mods: all, missing: vec![], note: Some("--tous : tous les mods installés".into()) };
    }
    let Some(p) = &profile else {
        return Selection { profile: None, mods: all, missing: vec![], note: Some("aucun profil trouvé, tous les mods sont pris".into()) };
    };
    match mods::read_active_mods(p) {
        ActiveMods::Parsed(names) => {
            let (mods, missing) = mods::resolve_active(&all, &names);
            Selection { profile, mods, missing, note: None }
        }
        ActiveMods::Unreadable(why) => Selection {
            profile,
            mods: all,
            missing: vec![],
            note: Some(format!(
                "{why} : impossible de lire la liste des mods actifs, tous les mods installés sont pris \
                 (mets `uset g_save_format \"2\"` dans config.cfg puis sauvegarde une fois pour que l'outil la lise)"
            )),
        },
    }
}

fn base_archives(paths: &GamePaths) -> Vec<(PathBuf, u64)> {
    let Some(dir) = &paths.game_dir else { return vec![] };
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("scs")))
        .map(|p| {
            let s = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            (p, s)
        })
        .collect();
    // def/core/locale d'abord (petits et lus en premier), puis le reste
    v.sort_by_key(|(_, s)| *s);
    v
}

fn ram() -> (u64, u64) {
    let Ok(mut sys) = sysinfo::System::new() else { return (0, 0) };
    sys.refresh_memory();
    (sys.total_memory(), sys.available_memory())
}

fn precharger(paths: &GamePaths, profil: Option<&str>, o: &PrewarmOpts) -> Result<()> {
    let sel = select_mods(paths, profil, o.tous);
    if let Some(n) = &sel.note {
        println!("Note : {n}");
    }
    let mut items = Vec::new();
    if let Some(p) = &sel.profile {
        println!("Profil : {}", p.display_name);
        if let Some(save) = mods::latest_save(&p.dir) {
            println!("Dernière sauvegarde : {}", save.file_name().unwrap_or_default().to_string_lossy());
            items.push(PlanItem { label: "sauvegarde".into(), files: mods::files_in(&save) });
        }
        items.push(PlanItem { label: "profil".into(), files: vec![(p.dir.join("profile.sii"), 0)] });
    }
    for m in &sel.mods {
        items.push(PlanItem { label: m.name.clone(), files: m.files() });
    }
    if !o.sans_base {
        for (f, s) in base_archives(paths) {
            let label = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            items.push(PlanItem { label, files: vec![(f, s)] });
        }
    }

    let (total_ram, free_ram) = ram();
    let budget = match o.budget_go {
        Some(g) => (g * 1024.0 * 1024.0 * 1024.0) as u64,
        None if free_ram > 0 => free_ram / 4 * 3,
        None => 8 << 30, // RAM inconnue : 8 Go par défaut
    };
    let plan = prewarm::build_plan(items, budget);
    let threads = o.threads.unwrap_or(if o.hdd { 1 } else { 4 });

    println!(
        "{} mod(s) | RAM : {} libre / {} | budget cache : {}",
        sel.mods.len(),
        human(free_ram),
        human(total_ram),
        human(budget)
    );
    println!("Pré-chargement de {} ({} fichiers, {} thread(s))…", human(plan.total), plan.files.len(), threads);
    let (read, dur) = prewarm::run(&plan, threads);
    println!("OK : {} lus en {:.1} s.", human(read), dur.as_secs_f64());
    if !plan.skipped.is_empty() {
        println!("Pas assez de RAM pour {} élément(s) : {}", plan.skipped.len(), plan.skipped.join(", "));
    }
    if !sel.missing.is_empty() {
        println!("Mods du profil introuvables sur le disque : {}", sel.missing.join(", "));
    }
    Ok(())
}

fn lancer(paths: &GamePaths, profil: Option<&str>, o: &PrewarmOpts, parallele: bool) -> Result<()> {
    if boost::wait_for_game(Duration::ZERO).is_some() {
        println!("Le jeu tourne déjà : pré-chargement pendant que tu es dans le menu.");
        precharger(paths, profil, o)?;
        return boost_game(Duration::ZERO);
    }
    if parallele {
        println!("Lancement d'ETS2…");
        boost::launch_via_steam()?;
        precharger(paths, profil, o)?;
    } else {
        precharger(paths, profil, o)?;
        println!("Lancement d'ETS2…");
        boost::launch_via_steam()?;
    }
    boost_game(Duration::from_secs(180))?;
    println!("\nTout est prêt : tu peux cliquer sur « Continuer ».");
    Ok(())
}

fn boost_game(timeout: Duration) -> Result<()> {
    println!("Attente du processus {}.exe…", boost::GAME_EXE);
    match boost::wait_for_game(timeout) {
        Some(pid) => match boost::set_high_priority(pid) {
            Ok(()) => println!("Jeu (PID {pid}) passé en priorité HAUTE."),
            Err(e) => println!("Priorité non modifiée : {e}"),
        },
        None => println!("Jeu non détecté."),
    }
    Ok(())
}

fn repack_mods(paths: &GamePaths, appliquer: bool) -> Result<()> {
    let locals: Vec<_> = mods::discover_all(paths)
        .into_iter()
        .filter(|m| m.source == ModSource::Local && m.path.is_file())
        .collect();
    let mut todo = Vec::new();
    for m in &locals {
        let fname = m.path.file_name().unwrap_or_default().to_string_lossy();
        match repack::inspect(&m.path) {
            repack::Inspect::Zip(info) if info.compressed_entries > 0 => {
                println!("  [à repacker] {fname} : {}", repack::describe(&info));
                todo.push((m.path.clone(), info));
            }
            repack::Inspect::Zip(_) => println!("  [déjà OK]    {fname}"),
            repack::Inspect::HashFs => println!("  [HashFS]     {fname} (format SCS, ignoré)"),
            repack::Inspect::Other(why) => println!("  [ignoré]     {fname} : {why}"),
        }
    }
    let extra: u64 = todo.iter().map(|(_, i)| i.uncompressed_size.saturating_sub(i.size_on_disk)).sum();
    println!("\n{} mod(s) à repacker, espace disque supplémentaire ≈ {}", todo.len(), human(extra));
    println!("(Les mods du Workshop ne sont pas modifiés : Steam les re-téléchargerait.)");
    if !appliquer {
        println!("Simulation uniquement. Relance avec `repack --appliquer` pour le faire.");
        return Ok(());
    }
    if boost::wait_for_game(Duration::ZERO).is_some() {
        anyhow::bail!("ferme le jeu avant de repacker");
    }
    for (p, _) in &todo {
        let fname = p.file_name().unwrap_or_default().to_string_lossy();
        print!("  {fname}… ");
        match repack::repack(p, &paths.backup_dir()) {
            Ok(()) => println!("OK"),
            Err(e) => println!("ÉCHEC ({e:#})"),
        }
    }
    println!("Originaux sauvegardés dans {}", paths.backup_dir().display());
    println!("Pour annuler : ets2-turbo restaurer");
    Ok(())
}

fn analyse(paths: &GamePaths, profil: Option<&str>) -> Result<()> {
    println!("== Dossiers ==");
    println!("Documents ETS2 : {}", paths.docs.display());
    match &paths.game_dir {
        Some(d) => println!("Jeu           : {}", d.display()),
        None => println!("Jeu           : non trouvé (utilise --steam)"),
    }
    for l in &paths.steam_libraries {
        println!("Bibliothèque  : {}", l.display());
    }
    for w in &paths.workshop_dirs {
        println!("Workshop      : {}", w.display());
    }

    let sel = select_mods(paths, profil, false);
    println!("\n== Profil ==");
    match &sel.profile {
        Some(p) => println!("{}", p.display_name),
        None => println!("aucun"),
    }
    if let Some(n) = &sel.note {
        println!("Note : {n}");
    }

    let total: u64 = sel.mods.iter().map(|m| m.size).sum();
    let base: u64 = base_archives(paths).iter().map(|(_, s)| s).sum();
    let (total_ram, free_ram) = ram();
    println!("\n== Mods ({}) : {} | jeu de base : {} ==", sel.mods.len(), human(total), human(base));
    let mut sorted = sel.mods.clone();
    sorted.sort_by(|a, b| b.size.cmp(&a.size));
    for m in sorted.iter().take(15) {
        let src = match m.source {
            ModSource::Local => "local   ",
            ModSource::Workshop(_) => "workshop",
        };
        println!("  {:>9}  {src}  {}", human(m.size), m.name);
    }
    if !sel.missing.is_empty() {
        println!("Introuvables : {}", sel.missing.join(", "));
    }

    let compressed = sel
        .mods
        .iter()
        .filter(|m| m.source == ModSource::Local && m.path.is_file())
        .filter(|m| matches!(repack::inspect(&m.path), repack::Inspect::Zip(ref i) if i.compressed_entries > 0))
        .count();

    println!("\n== RAM : {} libre / {} ==", human(free_ram), human(total_ram));
    println!("\n== Conseils ==");
    if total + base > free_ram / 4 * 3 {
        println!("- Tes mods + le jeu ({}) dépassent la RAM dispo : tout ne pourra pas être pré-chargé.", human(total + base));
        println!("  Ferme navigateur/Discord avant de jouer, ou désactive les mods inutiles.");
    } else {
        println!("- Tout tient en RAM : `ets2-turbo lancer` pré-chargera l'intégralité.");
    }
    if compressed > 0 {
        println!("- {compressed} mod(s) local(aux) compressé(s) : `ets2-turbo repack` peut alléger le travail du CPU.");
    }
    println!("- Ajoute `-nointro` dans les options de lancement Steam (saute les vidéos d'intro).");
    println!("- Mets le jeu ET le dossier Documents sur un SSD : c'est le gain le plus important.");
    println!("- Les gros mods de carte (ProMods, RusMap…) restent longs à charger : c'est le moteur du jeu.");
    println!("- Désabonne-toi des mods Workshop que tu n'utilises plus (ils sont scannés au démarrage).");
    Ok(())
}
