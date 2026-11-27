# ets2-turbo

Petit outil en Rust pour **réduire le temps de chargement d'Euro Truck Simulator 2**
après avoir cliqué sur « Continuer », même avec beaucoup de mods.

## Comment ça marche

Le chargement d'une partie moddée, c'est surtout lire des Go d'archives `.scs`
sur le disque, puis les décompresser et les analyser. L'outil s'attaque aux deux
premiers points :

1. **Pré-chargement en RAM.** Avant que tu cliques sur « Continuer », il lit les
   fichiers qui vont servir : ta dernière sauvegarde, les mods **actifs de ton
   profil** et les archives du jeu de base (`base.scs`, `def.scs`, DLC…).
   Windows les garde dans son cache mémoire, donc le jeu les relit ensuite
   depuis la RAM au lieu du disque. Gros gain sur un disque dur, gain moyen sur un SSD.
2. **Priorité CPU haute** pour `eurotrucks2.exe`.
3. **Repack sans compression** (optionnel) de tes mods locaux (dossier `mod`) :
   le jeu n'a plus besoin de les décompresser. Les originaux sont sauvegardés dans
   `Documents\Euro Truck Simulator 2\mod_backup_ets2turbo`, et `restaurer` les remet en place.

## Installation : rien à installer

1. Télécharge `dist/ets2-turbo.exe` (un seul fichier, aucune dépendance).
2. Double-clique dessus. C'est tout.

Au premier lancement, Windows peut afficher « Windows a protégé votre ordinateur »
(le fichier n'est pas signé) : clique sur **Informations complémentaires** puis
**Exécuter quand même**.

<details><summary>Recompiler soi-même (facultatif, développeurs)</summary>

`cargo build --release --target x86_64-pc-windows-gnu` (depuis Linux, avec mingw-w64),
ou simplement `cargo build --release` sous Windows.
</details>

## Utilisation

**Le plus simple : double-clique sur `ets2-turbo.exe`.** Il pré-charge tout,
lance ETS2 via Steam, passe le jeu en priorité haute et te dit quand tu peux
cliquer sur « Continuer ».

Commandes disponibles (dans un terminal) :

| Commande | Rôle |
|---|---|
| `ets2-turbo analyse` | Montre tes mods les plus lourds, la RAM et des conseils |
| `ets2-turbo lancer` | Pré-charge, lance le jeu, priorité haute (défaut au double-clic) |
| `ets2-turbo lancer --parallele` | Lance le jeu tout de suite et pré-charge pendant le menu |
| `ets2-turbo precharger` | Pré-charge seulement (pratique si le jeu tourne déjà) |
| `ets2-turbo boost` | Passe seulement le jeu en priorité haute |
| `ets2-turbo repack` | Liste les mods locaux compressés (simulation) |
| `ets2-turbo repack --appliquer` | Les réécrit sans compression (jeu fermé) |
| `ets2-turbo restaurer` | Remet les mods d'origine |

Options utiles :

- `--hdd` : ton jeu est sur un disque dur mécanique (lecture plus efficace sur un seul fil).
- `--budget-go 12` : mémoire max utilisée pour le cache (défaut : 75 % de la RAM libre).
- `--profil "Nom"` : choisir le profil (défaut : le dernier utilisé).
- `--tous` : pré-charger tous les mods installés, pas seulement ceux du profil.
- `--sans-base` : ne pas pré-charger les archives du jeu de base.
- `--docs` / `--steam` : chemins à indiquer si la détection automatique échoue.

### Lecture des mods actifs

L'outil lit la liste des mods actifs dans `profile.sii`. Si ce fichier est
chiffré (cas par défaut), il prend **tous** les mods installés à la place. Pour
qu'il ne prenne que les mods actifs, mets `uset g_save_format "2"` dans
`Documents\Euro Truck Simulator 2\config.cfg`, lance le jeu et sauvegarde une fois.

## Ce qu'il faut savoir

- **Pas de miracle garanti.** L'outil supprime l'attente due au disque, mais
  le jeu doit toujours analyser les mods sur un seul cœur CPU. Avec quelques mods
  sur un SSD, 30 s à 1 min est réaliste ; avec ProMods + d'autres grosses cartes,
  ce sera plus long quoi qu'on fasse.
- Le pré-chargement ne sert que si tu as assez de RAM libre : ferme navigateur et
  autres applis gourmandes. `analyse` te dit si tout tient.
- Le cache est vidé au redémarrage du PC : relance l'outil à chaque session de jeu.
- Les mods du Workshop ne sont jamais modifiés (Steam les re-téléchargerait).
- Ajoute aussi `-nointro` dans les options de lancement Steam du jeu.
