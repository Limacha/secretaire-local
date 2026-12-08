# Secrétaire IA Local

Un assistant personnel (secrétaire IA) **100 % local, hors ligne et respectueux de votre vie privée**, écrit en Rust et exécutable dans un conteneur **Podman** ou **Docker** à l'aide de deux fichiers YAML simples (`build.yaml` et `ia.yaml`).

- **Zéro cloud, zéro Internet à l'exécution** (aucun module réseau dans le code ; exécution verrouillée avec `network_mode: none` et `pull_policy: never`).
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
- **Fichier YAML / Compose (`build.yaml`, `ia.yaml`)** : fichier texte structuré par des espaces qui mémorise tous les réglages (mémoire, zéro réseau, dossier partagé, clavier) afin de ne pas avoir à les retaper au clavier.
- **`podman-compose`** : petit outil compagnon qui permet à la commande `podman compose` de lire les fichiers `build.yaml` et `ia.yaml` (avec Docker, `docker compose` est déjà intégré par défaut).
- **RAM disponible** : au moins 6 Go libres (8 Go maximum utilisés par le programme).
- **Espace disque** : environ 4 à 5 Go temporaires pour la construction + ~2,6 Go pour le fichier du modèle IA.
- **Connexion Internet** : nécessaire **uniquement pendant l'installation** (installation de Podman/Docker, construction de l'image, téléchargement du modèle). Ensuite, tout fonctionne hors ligne.

---

## Arborescence du projet

```text
secretaire-local/
├── README.md               <- Cette notice
├── Dockerfile              <- Recette de construction multi-étapes (Podman & Docker)
├── build.yaml              <- Fichier Compose dédié uniquement au build de l'image
├── ia.yaml                 <- Fichier Compose dédié au lancement hors ligne de l'IA
├── test.yaml               <- Fichier Compose dédié aux 8 tests unitaires hors ligne
├── .dockerignore           <- Empêche d'inclure data/ et target/ dans l'image
├── Cargo.toml              <- Configuration Rust et unique dépendance (llama-cpp-2)
├── src/
│   ├── main.rs             <- Menu interactif en français et orchestration générale
│   ├── time_util.rs        <- Dates, heures et validation (100 % std, zéro crate)
│   ├── llm.rs              <- Moteur IA local llama.cpp derrière le trait TextEngine
│   ├── text_tasks.rs       <- F4 (correction), F5 (résumé interne), F6 (pipeline)
│   ├── email.rs            <- F1 (brouillons texte + .eml RFC 5322, jamais envoyés)
│   ├── confirmation.rs     <- Porte de confirmation C7f (jeton unique + timeout 60s)
│   ├── calendar.rs         <- F2 + F3 (calendrier .ics RFC 5545, VALARM, backup, log)
│   └── tests.rs            <- Suite de 8 tests unitaires (C7, F6, F1, F2, F3)
└── data/                   <- Vos données persistantes (jamais intégrées dans l'image)
    ├── modele.gguf         <- Modèle IA local (Qwen3-4B-Q4_K_M.gguf renommé)
    ├── calendar.ics        <- Votre calendrier local (créé automatiquement)
    ├── actions.log         <- Journal local d'audit des actions calendrier
    ├── backups/            <- Sauvegardes automatiques du calendrier (.ics.bak)
    └── drafts/             <- Brouillons d'e-mails (.eml)
```

---

## Installation pas à pas (depuis zéro)

Suivez chaque étape dans l'ordre. Si vous utilisez **Docker** au lieu de **Podman**, `docker compose` est déjà inclus : remplacez simplement `podman compose` par `docker compose` aux étapes 5 et 6.

### Étape 1 — Installer Podman + `podman-compose` (recommandé) ou Docker

#### Option A : Linux (Debian / Ubuntu / Mint)

```bash
# Update package index and install Podman along with podman-compose
sudo apt update && sudo apt install -y podman podman-compose

# Verify both tools respond properly
podman --version
podman compose version
```

#### Option B : Linux (Fedora / RHEL / Rocky)

```bash
# Install Podman and podman-compose using DNF on Fedora-based distributions
sudo dnf install -y podman podman-compose

# Verify both tools respond properly
podman --version
podman compose version
```

*(Note SELinux sur Fedora / RHEL / Rocky : dans le fichier `ia.yaml`, remplacez la ligne `- ./data:/app/data` par `- ./data:/app/data:Z` afin d'autoriser le conteneur à lire et écrire dans `data/`.)*

#### Option C : macOS

1. Installez **Podman Desktop** depuis le site officiel de Podman (activez le fournisseur **Compose** dans les réglages de Podman Desktop), **ou** installez via Homebrew :
   ```bash
   # Install Podman and podman-compose via Homebrew on macOS
   brew install podman podman-compose
   ```
2. Initialisez la machine virtuelle Linux avec **6 Go de RAM (6 144 Mio)** :

```bash
# Create and start a Linux virtual machine with 6 GB of RAM on macOS
podman machine init --memory 6144 --disk-size 30
podman machine start
podman --version
podman compose version
```

#### Option D : Windows 10 / 11

1. Téléchargez et installez **Podman Desktop** (site officiel de Podman) ou **Docker Desktop**.
2. Acceptez l'activation de **WSL 2** si proposée, puis redémarrez Windows si demandé.
3. Allouez entre **6 Go et 8 Go de RAM** à la *Podman Machine* (ou dans *Resources* sous Docker Desktop).
4. Si vous utilisez **Podman Desktop**, activez le fournisseur **Compose** dans *Settings → Resources* (un clic dans l'interface). Avec **Docker Desktop**, `docker compose` est déjà prêt.
5. Ouvrez **PowerShell** et vérifiez :

```powershell
# Verify that Podman and its Compose provider are accessible from PowerShell
podman --version
podman compose version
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

Vérifiez que tous les fichiers suivants sont bien en place (sans extension `.txt` cachée sous Windows, et avec des **espaces uniquement** pour l'indentation des fichiers `.yaml`) :

- À la racine de `secretaire-local/` : `Cargo.toml`, `.dockerignore`, `Dockerfile`, `build.yaml`, `ia.yaml`, `README.md`.
- Dans `secretaire-local/src/` : `main.rs`, `time_util.rs`, `llm.rs`, `text_tasks.rs`, `email.rs`, `confirmation.rs`, `calendar.rs`, `tests.rs`.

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

### Étape 5 — Construire l'image via `build.yaml` (dernière étape nécessitant Internet)

Depuis le dossier `secretaire-local/`, lancez la commande de construction (3 à 8 minutes la première fois ; quelques secondes lors des reconstructions suivantes grâce au cache de `llama.cpp`) :

**Avec Podman :**

```bash
# Build the local image using build.yaml (no extra flags needed)
podman compose -f build.yaml build
```

**Avec Docker :**

```bash
# Build the local image using build.yaml with Docker Compose
docker compose -f build.yaml build
```

*(Alternative sans `podman-compose` : `podman build -t secretaire-local:1.0 .`)*

---

### Étape 6 — Lancer le secrétaire hors ligne via `ia.yaml`

Vous pouvez maintenant couper Internet. Tous les verrous de sécurité sont déjà inscrits dans `ia.yaml` (`pull_policy: never`, `network_mode: none`, `mem_limit: 8g`, `memswap_limit: 8g`, volume `./data:/app/data`, mode clavier interactif).

**Avec Podman (Linux, macOS, Windows PowerShell) :**

```bash
# Run the local AI secretary offline using ia.yaml (removes temp container on exit)
podman compose -f ia.yaml run --rm ia
```

**Avec Docker (Linux, macOS, Windows PowerShell) :**

```bash
# Run the local AI secretary offline using ia.yaml with Docker Compose
docker compose -f ia.yaml run --rm ia
```

*(Pourquoi `run --rm ia` et pas `up` ? Parce que `run` connecte directement votre clavier au menu interactif, et `--rm` supprime le conteneur temporaire dès que vous quittez tout en gardant vos données intactes dans `data/`.)*

*(Alternative directe sans `podman-compose` : `podman run --rm -it --network=none --memory=8g --memory-swap=8g -v "$(pwd)/data:/app/data" secretaire-local:1.0`)*

---

## Utilisation du menu principal

Au lancement, le menu propose 5 entrées :

1. **`[F4]` Corriger un texte** : collez votre texte, tapez `FIN` sur une nouvelle ligne pour obtenir la version corrigée.
2. **`[F5 + F6]` Résumer un texte** : collez votre texte puis `FIN` ; le programme exécute automatiquement le résumé (F5) puis la reformulation + correction (F6).
3. **`[F1]` Rédiger un brouillon d'e-mail** : renseignez destinataire, objet, ton et points clés ; copiez le résultat et/ou enregistrez un `.eml` dans `data/drafts/`.
4. **`[F2 + F3]` Calendrier local et rappels** : lister, rechercher, ajouter, modifier ou supprimer un événement/tâche/rappel (avec porte de confirmation C7), ou lancer le mode veille rappels.
5. **Quitter** : ferme proprement le programme et nettoie le conteneur temporaire (`--rm`).

---

## Tests automatisés et mesure RAM (vérification C2 et C7)

### Lancer la suite de tests via `test.yaml` (0 dépendance externe, 100 % hors ligne)

La suite de tests (`src/tests.rs`) s'appuie sur le fichier `test.yaml` (qui vise l'étape `builder`, coupe le réseau via `network_mode: none` et ne monte pas `./data` pour ne jamais toucher à votre vrai calendrier). Elle prouve automatiquement :
- règle **C7** : refus `"no"`, entrée vide, entrée inconnue, délai dépassé (`timeout`) et `"modify"` laissent `calendar.ics` intact ; seul `"yes"` écrit les données exactes, crée une sauvegarde horodatée à chaque écriture et trace tout dans `actions.log` ;
- règle **F6** : tout résumé appelle obligatoirement F5 (résumé brut) puis F6 (reformulation + correction) ;
- règle **F1** : brouillon `.eml` conforme RFC 5322 (`X-Unsent: 1`, protection anti-injection d'en-têtes) ;
- règle **F3** : déclenchement exact des rappels dans leur fenêtre horaire.

**Avec Podman :**

```bash
# Run all 8 unit tests offline using test.yaml
podman compose -f test.yaml run --rm tests
```

**Avec Docker :**

```bash
# Run all 8 unit tests offline using test.yaml with Docker Compose
docker compose -f test.yaml run --rm tests
```

Si vous avez modifié du code dans `src/`, reconstruisez d'abord l'image de test (quelques secondes grâce au cache `llama.cpp`) :

```bash
# Rebuild test image after editing src/ files, then run tests offline
podman compose -f test.yaml build
podman compose -f test.yaml run --rm tests
```

*(Alternative sans `podman-compose` : `podman build --target builder -t secretaire-local:test .` puis `podman run --rm --network=none secretaire-local:test cargo test --release --offline -- --nocapture`.)*

### Vérifier la limite de 8 Go et mesurer le pic réel de RAM (C2)

1. Dans un **Terminal 1**, lancez le secrétaire via `ia.yaml` et exécutez l'option `2` (Résumé F5+F6) :

```bash
podman compose -f ia.yaml run --rm ia
```

2. Avant de quitter le programme, ouvrez un **Terminal 2** pour vérifier que la colonne `LIMIT` affiche bien `8GiB` et relever le **pic maximal noyau (`VmHWM`)** :

```bash
# 1. Check live memory usage and verify that podman-compose applied the 8 GiB limit
podman stats --no-stream

# 2. Find the running container name and inspect exact Linux kernel peak RAM (VmHWM)
podman ps --format "{{.Names}}"
podman exec <NOM_DU_CONTENEUR> sh -c 'grep -E "VmHWM|VmRSS" /proc/1/status'
```
*(Remplacez `<NOM_DU_CONTENEUR>` par le nom affiché par `podman ps`, ou remplacez `podman` par `docker`.)*

---

## Build final autonome sans conteneur (C4 strict sous Linux)

Pour embarquer `libstdc++` statiquement et retirer la dépendance d'exécution `libgomp`, mettez à jour la ligne `[dependencies]` dans `Cargo.toml` :

```toml
[dependencies]
llama-cpp-2 = { version = "0.1.161", default-features = false, features = ["static-stdcxx"] }
```

Puis reconstruisez l'image `1.0` avec `build.yaml`, extrayez l'exécutable unique et vérifiez ses bibliothèques partagées avec `ldd` :

```bash
# Build final release image via build.yaml and extract the single standalone Linux binary
podman compose -f build.yaml build
podman create --name extract-final secretaire-local:1.0
podman cp extract-final:/usr/local/bin/secretaire ./secretaire
podman rm extract-final

# Verify remaining dynamic links (only standard OS libc/libm should remain)
ldd ./secretaire

# Run directly on Linux without Podman, podman-compose, or Docker (reads ./data automatically)
./secretaire
```

---

## Restaurer une sauvegarde du calendrier (C7e)

Avant chaque écriture, une sauvegarde horodatée est créée dans `data/backups/`. Pour annuler une modification :

```bash
# List available backups and restore the chosen one
ls -lh data/backups/
cp data/backups/calendar_AAAAMMJJ_HHMMSS.ics.bak data/calendar.ics
```

---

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
| `Looking up compose provider failed` | `podman-compose` non installé | Installez `podman-compose` (`sudo apt install -y podman-compose` ou `sudo dnf install -y podman-compose`, ou activez Compose dans Podman Desktop). |
| Erreur de syntaxe YAML au lancement | Touche `Tab` utilisée dans `build.yaml` ou `ia.yaml` | Remplacez toute tabulation par des espaces (2 espaces par niveau). |
| `no Containerfile or Dockerfile found` | Mauvais dossier ou extension `.txt` cachée | Placez-vous dans `secretaire-local/` et vérifiez les noms exacts (`Dockerfile`, `build.yaml`, `ia.yaml`). |
| `Impossible de trouver le modele` | Fichier absent ou mal nommé | Vérifiez que le fichier s'appelle exactement `data/modele.gguf`. |
| `Permission denied` sur `/app/data` | Droits Linux ou SELinux | Dans `ia.yaml`, remplacez `- ./data:/app/data` par `- ./data:/app/data:Z` sur Fedora/SELinux (ou vérifiez les droits du dossier `data/`). |
| `podman stats` n'affiche pas `8GiB` en limite | Ancienne version de `podman-compose` | Utilisez la commande directe `podman run --rm -it --network=none --memory=8g --memory-swap=8g ...` indiquée à l'Étape 6. |
| Compilation interrompue (`killed` / code `137`) | Manque de RAM pendant la compilation C++ | Augmentez la mémoire de Podman Machine ou Docker Desktop à au moins 6 Go. |
| Erreur `git not found` pendant `build` | Outil `git` requis par `llama-cpp-sys-2` | Ajoutez `git` dans `apt-get install` du Stage 1 du `Dockerfile`. |
| Erreur de compilation dans `src/llm.rs` | Évolution mineure de l'API `llama-cpp-2` | Seul `src/llm.rs` dépend de `llama-cpp-2` ; vérifiez les signatures exactes de la version installée. |

---

## État d'avancement du projet

- **Projet complet (Étapes 1 à 9 + YAML)** : architecture hors ligne, budget RAM (< 8 Go), orchestration simplifiée via `build.yaml` et `ia.yaml`, implémentation complète (F1–F6 + porte de confirmation C7), suite de 8 tests automatisés (`src/tests.rs`), build autonome Linux et documentation complète.

Project made by gemini neon high 09/12/2026
README made by gemini neon high 09/12/2026