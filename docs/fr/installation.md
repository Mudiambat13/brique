# Installer BRIQUE

[Documentation en français](README.md) · [English](../../README.md#getting-started)

L'installation donne deux commandes :

* `brique` compile et exécute les programmes ;
* `stone` gère les projets et les paquets.

Il n'y a pas encore de version prête à télécharger : on compile BRIQUE avec
Rust. Cela prend quelques minutes, une seule fois.

## 1. Préparer l'ordinateur

| Système | À installer |
|---|---|
| Linux (Debian, Ubuntu) | `sudo apt install build-essential git` |
| macOS | `xcode-select --install` |
| Windows | [Git](https://git-scm.com/download/win), et les outils C++ de Visual Studio, que l'installateur de Rust propose |

Installez ensuite **Rust 1.97 ou plus récent** avec [rustup](https://rustup.rs).
Si Rust est déjà là, mettez-le à jour :

```sh
rustup update stable
rustc --version
```

## 2. Installer `brique` et `stone`

```sh
git clone https://github.com/Mudiambat13/brique
cd brique
cargo install --path crates/brique-cli
```

## 3. Vérifier

Ouvrez un **nouveau** terminal :

```sh
brique --version
stone --version
brique run examples/hello.bq
```

## 4. Créer un projet

```sh
stone new mon-app
cd mon-app
brique run
```

Le programme est dans `src/main.bq`. Pour l'écrire confortablement, installez
[l'extension VS Code](vscode.md).

## Mettre à jour

```sh
cd brique
git pull
cargo install --path crates/brique-cli
```

## Désinstaller

```sh
cargo uninstall brique-cli
```

## En cas de problème

| Message | Solution |
|---|---|
| `brique: command not found`, ou « n'est pas reconnu » | Le dossier des programmes de Cargo n'est pas dans le `PATH`. Ajoutez `~/.cargo/bin` (Windows : `%USERPROFILE%\.cargo\bin`), puis ouvrez un nouveau terminal. |
| `linker 'cc' not found` ou `link.exe not found` | Il manque le compilateur C de l'étape 1. |
| `requires rustc 1.97` | Lancez `rustup update stable`. |
| Votre Rust ne peut pas être mis à jour | Ajoutez `--no-default-features` à `cargo install` : vous aurez tout sauf le [code natif](natif.md). |
