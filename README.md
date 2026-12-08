# Secrétaire IA Local

Un assistant personnel (secrétaire IA) **100 % local, hors ligne et respectueux de votre vie privée**, écrit en Rust et exécutable dans un conteneur **Podman** ou **Docker**.

- **Zéro cloud, zéro Internet à l'exécution** (aucun module réseau dans le code ; exécution verrouillée avec `--network=none`).
- **Plafond strict de 8 Go de RAM** (consommation estimée autour de ~3,75 Go avec un modèle 4B quantifié ; moins de 10 Mo pour les actions calendrier seules grâce au chargement paresseux du modèle).
- **Sécurité maximale** : ne peut jamais envoyer d'e-mail (brouillons uniquement) et ne modifie jamais votre calendrier sans votre accord explicite (`yes`).

---

## Fonctionnalités implémentées

| Code | Fonctionnalité | Comportement garanti |
| :--- | :--- | :--- |
| **F1** | Rédaction d'e-mails | Produit un texte prêt à copier et enregistre sur demande un brouillon `.eml` (RFC 5322, en-tête `X-Unsent: 1`) dans `data/drafts/`. **N'envoie jamais rien.** |
| **F2** | Calendrier local | Lit et écrit un fichier portable `data/calendar.ics` (RFC 5545 : `VEVENT` et `VTODO`), protégé par la porte de confirmation (C7). |
| **F3** | Rappels locaux | Enregistre des rappels `VALARM` dans `calendar.ics` (soumis à C7) + alerte locale dans le terminal (message + signal sonore `\x07`). |
| **F4** | Correction de texte | Corrige l'orthographe et la grammaire en français. |
| **F5** | Résumé de texte | Résume un texte fourni localement (étape interne privée). |
| **F6** | Pipeline obligatoire | Tout résumé (F5) passe **automatiquement** par une étape de reformulation + correction avant affichage. |

### Garanties sur le calendrier (règle C7)

1. Toute **lecture** (liste ou recherche) est annoncée en clair avant exécution et journalisée.
2. Toute **écriture** (ajout, modification, suppression d'événement, tâche ou rappel) vérifie d'abord l'absence d'ambiguïté (date, heure, fuseau horaire), affiche les données exactes à écrire, puis attend votre réponse (`yes` / `no` / `modify`).
3. Une réponse vide, inconnue ou un délai dépassé (60 secondes) équivaut toujours à **`no`** (aucune écriture).
4. Ce verrou est imposé par le **système de types Rust** (`Confirmation` à champ privé et usage unique dans `src/confirmation.rs`), pas seulement par une consigne donnée à l'IA.
5. Avant chaque écriture, une sauvegarde horodatée est créée dans `data/backups/`, suivie d'une écriture atomique.
6. Chaque action (lecture, écriture confirmée ou refusée) est tracée dans `data/actions.log`.

---

## Prérequis et vocabulaire de base

- **Terminal** : fenêtre texte dans laquelle vous tapez des commandes (*Terminal* sur macOS/Linux, *PowerShell* sur Windows).
- **Conteneur (Podman ou Docker)** : boîte isolée qui contient le programme et ses outils sans modifier le reste de votre ordinateur.
- **RAM disponible** : au moins 6 Go libres (8 Go maximum utilisés par le programme).
- **Espace disque** : environ 4 à 5 Go temporaires pour la construction + ~2,6 Go pour le fichier du modèle IA.
- **Connexion Internet** : nécessaire **uniquement pendant l'installation** (installation de Podman/Docker, construction de l'image, téléchargement du modèle). Ensuite, tout fonctionne hors ligne.

---

## Arborescence du projet

```text
secretaire-local/
├── README.md               <- Cette notice
├── Dockerfile              <- Recette de construction multi-étapes (Podman & Docker)
├── .dockerignore           <- Empêche d'inclure data/ et target/ dans l'image
├── Cargo.toml              <- Configuration Rust et unique dépendance (llama-cpp-2)
├── src/
│   ├── main.rs             <- Menu interactif en français et orchestration générale
│   ├── time_util.rs        <- Dates, heures et validation (100 % std, zéro crate)
│   ├── llm.rs              <- Moteur IA local llama.cpp derrière le trait TextEngine
│   ├── text_tasks.rs       <- F4 (correction), F5 (résumé interne), F6 (pipeline)
│   ├── email.rs            <- F1 (brouillons texte + .eml RFC 5322, jamais envoyés)
│   ├── confirmation.rs     <- Porte de confirmation C7f (jeton unique + timeout 60s)
│   └── calendar.rs         <- F2 + F3 (calendrier .ics RFC 5545, VALARM, backup, log)
└── data/                   <- Vos données persistantes (jamais intégrées dans l'image)
    ├── modele.gguf         <- Modèle IA local (Qwen3-4B-Q4_K_M.gguf renommé)
    ├── calendar.ics        <- Votre calendrier local (créé automatiquement)
    ├── actions.log         <- Journal local d'audit des actions calendrier
    ├── backups/            <- Sauvegardes automatiques du calendrier (.ics.bak)
    └── drafts/             <- Brouillons d'e-mails (.eml)
```

---

## Installation pas à pas (depuis zéro)

Suivez chaque étape dans l'ordre. Si vous utilisez **Docker** au lieu de **Podman**, remplacez simplement `podman` par `docker` aux étapes 5 et 6.

### Étape 1 — Installer Podman (recommandé) ou Docker

#### Option A : Linux (Debian / Ubuntu / Mint)

```bash
# Update package index and install Podman on Debian/Ubuntu
sudo apt update && sudo apt install -y podman
podman --version
```

#### Option B : Linux (Fedora / RHEL / Rocky)

```bash
# Install Podman using DNF on Fedora-based distributions
sudo dnf install -y podman
podman --version
```

#### Option C : macOS

1. Installez **Podman Desktop** depuis le site officiel de Podman (ou via Homebrew : `brew install podman`).
2. Initialisez la machine virtuelle Linux avec **6 Go de RAM (6 144 Mio)** :

```bash
# Create and start a Linux virtual machine with 6 GB of RAM on macOS
podman machine init --memory 6144 --disk-size 30
podman machine start
podman --version
```

#### Option D : Windows 10 / 11

1. Téléchargez et installez **Podman Desktop** (site officiel de Podman) ou **Docker Desktop**.
2. Acceptez l'activation de **WSL 2** si proposée, puis redémarrez Windows si demandé.
3. Allouez entre **6 Go et 8 Go de RAM** à la *Podman Machine* (ou dans *Resources* sous Docker Desktop).
4. Ouvrez **PowerShell** et vérifiez :

```powershell
# Verify that Podman is accessible from PowerShell
podman --version
```

---

### Étape 2 — Créer les dossiers du projet

Sous **Linux / macOS / Git Bash** :

```bash
# Create project folders and persistent data subdirectories
mkdir -p secretaire-local/src secretaire-local/data/backups secretaire-local/data/drafts
cd secretaire-local
```

Sous **Windows (PowerShell)** :

```powershell
# Create project folders and persistent data subdirectories on Windows
New-Item -ItemType Directory -Force -Path secretaire-local\src, secretaire-local\data\backups, secretaire-local\data\drafts
Set-Location secretaire-local
```

---

### Étape 3 — Placer les fichiers du projet

Vérifiez que tous les fichiers suivants sont bien en place (sans extension `.txt` cachée sous Windows) :

- À la racine de `secretaire-local/` : `Cargo.toml`, `.dockerignore`, `Dockerfile`, `README.md`.
- Dans `secretaire-local/src/` : `main.rs`, `time_util.rs`, `llm.rs`, `text_tasks.rs`, `email.rs`, `confirmation.rs`, `calendar.rs`.

---

### Étape 4 — Télécharger le modèle de langage local (une seule fois)

1. Recherchez sur **Hugging Face** le dépôt officiel **Qwen3-4B** au format **GGUF** (`Qwen/Qwen3-4B-GGUF`, licence libre Apache 2.0).
2. Téléchargez la variante **`Q4_K_M`** (~2,5 à 2,6 Go).
3. Placez ce fichier dans `data/` et renommez-le exactement en **`modele.gguf`** (`secretaire-local/data/modele.gguf`).

Vérifiez sa présence :

```bash
# Linux / macOS: check model presence and size
ls -lh data/modele.gguf
```

```powershell
# Windows PowerShell: check model presence and size
Get-Item data\modele.gguf
```

---

### Étape 5 — Construire l'image du conteneur (dernière étape nécessitant Internet)

Depuis `secretaire-local/` (3 à 8 minutes la première fois ; quelques secondes lors des reconstructions suivantes grâce au cache de `llama.cpp`) :

```bash
# Build the multi-stage container image (replace podman with docker if needed)
podman build -t secretaire-local:0.1 .
```

---

### Étape 6 — Lancer le secrétaire (100 % hors ligne)

Vous pouvez maintenant couper Internet. Les options de lancement garantissent :
- `--network=none` : **zéro accès réseau** (C1, C6).
- `--memory=8g --memory-swap=8g` : **plafond strict à 8 Go de RAM** (C2).
- `-v .../data:/app/data` : vos données restent sur votre disque dur.

#### Avec Podman (Linux / macOS)

```bash
# Run offline with a strict 8 GB RAM cap (add :Z at the end of -v on Fedora/SELinux)
podman run --rm -it --network=none --memory=8g --memory-swap=8g \
  -v "$(pwd)/data:/app/data" \
  secretaire-local:0.1
```

#### Avec Docker (Linux / macOS / Git Bash)

```bash
# Run offline with a strict 8 GB RAM cap using Docker
docker run --rm -it --network=none --memory=8g --memory-swap=8g \
  -v "$(pwd)/data:/app/data" \
  secretaire-local:0.1
```

#### Sous Windows (PowerShell)

```powershell
# Run offline on Windows PowerShell (replace podman with docker if needed)
podman run --rm -it --network=none --memory=8g --memory-swap=8g `
  -v "${PWD}\data:/app/data" `
  secretaire-local:0.1
```

#### Option avancée (Linux uniquement) : exécuter sans Podman ni Docker (C4 strict)

```bash
# Extract the standalone binary onto your Linux host
podman create --name temp-extract secretaire-local:0.1
podman cp temp-extract:/usr/local/bin/secretaire ./secretaire
podman rm temp-extract

# Run directly on Linux (reads ./data automatically)
./secretaire
```

---

## Utilisation du menu principal

Au lancement, le menu propose 5 entrées :

1. **`[F4]` Corriger un texte** : collez votre texte, tapez `FIN` sur une nouvelle ligne pour obtenir la version corrigée.
2. **`[F5 + F6]` Résumer un texte** : collez votre texte puis `FIN` ; le programme exécute automatiquement le résumé (F5) puis la reformulation + correction (F6).
3. **`[F1]` Rédiger un brouillon d'e-mail** : renseignez destinataire, objet, ton et points clés ; copiez le résultat et/ou enregistrez un `.eml` dans `data/drafts/`.
4. **`[F2 + F3]` Calendrier local et rappels** : lister, rechercher, ajouter, modifier ou supprimer un événement/tâche/rappel (avec porte de confirmation C7), ou lancer le mode veille rappels.
5. **Quitter** : ferme proprement le programme.

### Limites connues des rappels locaux (F3)

- Le programme doit être lancé (ou en mode veille) pour afficher une alerte dans le terminal (`\x07`). Pour des notifications système quand le programme est fermé, importez `data/calendar.ics` dans votre application calendrier (Thunderbird, Apple Calendar, Outlook...).
- Dans un conteneur sans bibliothèque de fuseaux horaires externe, renseignez de préférence un décalage explicite comme `+01:00` (hiver) ou `+02:00` (été) pour que l'alerte interne soit précise à la minute près.

---

## Restaurer une sauvegarde du calendrier (C7e)

Avant chaque écriture, une sauvegarde est créée dans `data/backups/`. Pour annuler la dernière modification :

```bash
# List available backups and restore the chosen one
ls -lh data/backups/
cp data/backups/calendar_AAAAMMJJ_HHMMSS.ics.bak data/calendar.ics
```

---

## Tests automatisés et mesure RAM (vérification C2 et C7)

### Lancer la suite de tests (0 dépendance externe, 100 % hors ligne)

La suite de tests (`src/tests.rs`) prouve automatiquement :
- règle **C7** : refus `"no"`, entrée vide, entrée inconnue, délai dépassé (`timeout`) et `"modify"` laissent `calendar.ics` intact ; seul `"yes"` écrit les données exactes, crée une sauvegarde horodatée à chaque écriture et trace tout dans `actions.log` ;
- règle **F6** : tout résumé appelle obligatoirement F5 (résumé brut) puis F6 (reformulation + correction) ;
- règle **F1** : brouillon `.eml` conforme RFC 5322 (`X-Unsent: 1`, protection anti-injection d'en-têtes) ;
- règle **F3** : déclenchement exact des rappels dans leur fenêtre horaire.

```bash
# Build the builder stage (contains Cargo) and run all unit tests offline
podman build --target builder -t secretaire-local:test .
podman run --rm --network=none secretaire-local:test \
  cargo test --release --offline -- --nocapture
```
*(Remplacez `podman` par `docker` si vous utilisez Docker.)*

### Mesurer le pic réel de RAM sous 8 Go (C2)

1. Dans un **Terminal 1**, lancez le conteneur nommé `secretaire-ram-test` avec le plafond `--memory=8g --memory-swap=8g` et exécutez l'option `2` (Résumé F5+F6) :

```bash
podman run --rm -it --name secretaire-ram-test \
  --network=none --memory=8g --memory-swap=8g \
  -v "$(pwd)/data:/app/data" \
  secretaire-local:0.1
```

2. Avant de quitter le programme, relevez la consommation instantanée et le **pic maximal noyau (`VmHWM`)** dans un **Terminal 2** :

```bash
# Live container memory usage vs. 8 GiB limit
podman stats --no-stream secretaire-ram-test

# Exact Linux kernel peak RAM (VmHWM) and current RAM (VmRSS) of the secretary (PID 1)
podman exec secretaire-ram-test sh -c 'grep -E "VmHWM|VmRSS" /proc/1/status'
```
---

## Build final autonome (C4 strict sous Linux)

Pour embarquer `libstdc++` statiquement et retirer la dépendance d'exécution `libgomp`, mettez à jour la ligne `[dependencies]` dans `Cargo.toml` :

```toml
[dependencies]
llama-cpp-2 = { version = "0.1.161", default-features = false, features = ["static-stdcxx"] }
```

Puis compilez l'image finale `1.0`, extrayez l'exécutable unique et vérifiez ses bibliothèques partagées avec `ldd` :

```bash
# Build final release image and extract the single standalone Linux binary
podman build -t secretaire-local:1.0 .
podman create --name extract-final secretaire-local:1.0
podman cp extract-final:/usr/local/bin/secretaire ./secretaire
podman rm extract-final

# Verify remaining dynamic links (only standard OS libc/libm should remain)
ldd ./secretaire

# Run directly on Linux without Podman or Docker
./secretaire
```

## Restrictions et limites connues

- **RAM** : estimée à ~3,75 Go (contexte plafonné à `4096` tokens pour rester sous 8 Go) ; fermez les applications lourdes sur une machine n'ayant que 8 Go de RAM physique totale.
- **Longueur de texte** : ~2 500 à 3 000 mots maximum par appel (limite `4096` tokens).
- **Vitesse** : exécution sur CPU seul ; le pipeline F5+F6 effectue 2 passes successives.
- **Calendrier `.ics`** : gère `VEVENT`, `VTODO` et `VALARM`, mais pas encore les événements récurrents (`RRULE`) ni le repliement strict à 75 octets.
- **Fuseaux horaires et rappels (F3)** : utilisez un décalage numérique explicite (`+01:00`, `+02:00`, `UTC`) pour une alerte interne exacte ; l'alerte interne fonctionne tant que le programme est ouvert (terminal + `\x07`). Importez `data/calendar.ics` dans votre agenda système pour des notifications en arrière-plan.
- **Timeout C7 (60 s)** : annule immédiatement et sûrement toute écriture, mais peut nécessiter un appui sur Entrée pour reprendre la main au menu en raison de `stdin` bloquant en Rust `std`.

---

## Dépannage rapide

| Problème constaté | Cause probable | Solution |
| :--- | :--- | :--- |
| `podman` / `docker` non reconnu | Terminal ouvert avant l'installation | Fermez et rouvrez le terminal (ou redémarrez Windows). |
| `no Containerfile or Dockerfile found` | Mauvais dossier ou extension `.txt` cachée | Placez-vous dans `secretaire-local/` et vérifiez le nom exact `Dockerfile`. |
| Erreur de compilation dans `src/llm.rs` | Évolution mineure de l'API `llama-cpp-2` | Seul `src/llm.rs` dépend de `llama-cpp-2` ; vérifiez les signatures exactes dans la documentation de la version installée. |
| `Permission denied` sur `/app/data` | Droits Linux ou SELinux | Ajoutez `:Z` après `/app/data` avec Podman (SELinux), ou `--user "$(id -u):$(id -g)"` avec Docker sur Linux. |
| Compilation interrompue (`killed` / code `137`) | Manque de RAM pendant la compilation C++ | Augmentez la mémoire de Podman Machine ou Docker Desktop à au moins 6 Go. |
| Erreur `git not found` pendant `build` | Outil `git` requis par `llama-cpp-sys-2` | Ajoutez `git` dans `apt-get install` du Stage 1 du `Dockerfile`. |

---

## État d'avancement du projet

- **Étapes 1 à 9 terminées** : architecture, budget RAM (< 8 Go), conteneurisation Podman/Docker, implémentation complète (F1–F6 + porte de confirmation C7), suite de 8 tests automatisés (`src/tests.rs`), build autonome et documentation complète.

Project made by gemini neon high 09/12/2026
README made by gemini neon high 09/12/2026