# Installer BRIQUE

[Documentation en français](README.md) · [English](../../README.md#getting-started)

L'installation donne deux commandes :

* `brique` compile et exécute les programmes ;
* `stone` gère les projets et les paquets.

## 1. Installer

### Linux et macOS

```sh
curl -fsSL https://github.com/Mudiambat13/brique/releases/latest/download/install.sh | sh
```

Si l'installateur affiche une ligne à copier pour le `PATH`, lancez-la.

### Windows

Ouvrez **PowerShell** et lancez :

```powershell
irm https://github.com/Mudiambat13/brique/releases/latest/download/install.ps1 | iex
```

### Sans installateur

Prenez l'archive de votre système sur la
[page des versions](https://github.com/Mudiambat13/brique/releases/latest),
et mettez `brique` et `stone` dans un dossier du `PATH`.

| Système | Archive |
|---|---|
| Linux, Intel ou AMD | `brique-x86_64-linux.tar.gz` |
| Linux, ARM | `brique-aarch64-linux.tar.gz` |
| Mac Apple (M1 et suivants) | `brique-aarch64-macos.tar.gz` |
| Mac Intel | `brique-x86_64-macos.tar.gz` |
| Windows, Intel ou AMD | `brique-x86_64-windows.zip` |

Il faut Linux avec glibc 2.28 (Debian 10, Ubuntu 20.04) ou plus récent, ou macOS 11
ou plus récent. `SHA256SUMS` donne l'empreinte de chaque fichier ; l'installateur la
vérifie.

## 2. Vérifier

Ouvrez un **nouveau** terminal :

```sh
brique --version
stone --version
```

## 3. Créer un projet

```sh
stone new mon-app
cd mon-app
brique run
```

Le programme est dans `src/main.bq`. Pour l'écrire confortablement, installez
[l'extension VS Code](vscode.md).

Pour utiliser des paquets venus de git, il faut aussi `git`. Pour faire des
exécutables avec `brique build`, il faut un compilateur C :
`sudo apt install gcc` sous Debian et Ubuntu, `xcode-select --install` sous macOS.
Les exécutables ne sont pas encore possibles sous Windows.

## Mettre à jour

Relancez la commande d'installation. Pour une version précise, sous Linux et macOS :

```sh
curl -fsSL https://github.com/Mudiambat13/brique/releases/latest/download/install.sh | BRIQUE_VERSION=0.10.0 sh
```

## Désinstaller

Supprimez le dossier `.brique` de votre dossier personnel, et la ligne ajoutée au
`PATH`.

## Construire à partir des sources

Pour un autre système, ou pour la branche `main`. Il faut
[Rust](https://rustup.rs) 1.97 ou plus récent et un compilateur C (sous Windows, les
outils C++ de Visual Studio) :

```sh
git clone https://github.com/Mudiambat13/brique
cd brique
cargo install --path crates/brique-cli
```

Avec un Rust plus ancien, ajoutez `--no-default-features` : vous aurez tout sauf le
[code natif](natif.md).

## En cas de problème

| Message | Solution |
|---|---|
| `brique: command not found`, ou « n'est pas reconnu » | Ouvrez un nouveau terminal. Sinon, ajoutez `~/.brique/bin` (Windows : `%USERPROFILE%\.brique\bin`) au `PATH`. |
| `Another brique comes first` | Une version installée avec Cargo passe avant : `cargo uninstall brique-cli`. |
| macOS refuse d'ouvrir un programme téléchargé avec le navigateur | Les programmes ne sont pas signés. Utilisez l'installateur, ou lancez `xattr -d com.apple.quarantine brique stone`. |
| Windows affiche « Windows a protégé votre ordinateur » | Même raison : **Informations complémentaires**, puis **Exécuter quand même**. |
| `no ready-made version` | Construisez à partir des sources. |
| `linker 'cc' not found` | Il manque le compilateur C. |
