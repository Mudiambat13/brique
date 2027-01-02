<h1 align="center">
  <img src="assets/brique-banner.svg" alt="Langage de programmation BRIQUE" width="100%">
</h1>

[English](README.md) · **Français**

**Un langage de programmation à typage statique, écrit en Rust.**

BRIQUE est un langage généraliste, pensé autour du typage statique, d'une
exécution prévisible et d'un bytecode vérifié. Il a son propre analyseur, son
vérificateur de types, son bytecode, sa machine virtuelle, un générateur de code
natif fondé sur Cranelift, et son gestionnaire de paquets, Stone.

> **État :** 0.25.0, avant la première version stable. Jusqu'à la 1.0.0, chaque
> version peut changer le langage : voir le [journal des versions](CHANGELOG.md)
> (en anglais).

```rust bq
// Tout type qui a une aire est une forme.
trait Forme {
    fn aire(self) -> Float;
}

struct Cercle {
    rayon: Float
}

impl Forme for Cercle {
    fn aire(self) -> Float {
        return 3.14159 * self.rayon * self.rayon;
    }
}

// Marche sur une liste de n'importe quelle sorte de formes.
fn total<T: Forme>(formes: List<T>) -> Float {
    var somme = 0.0;
    for f in formes {
        somme += f.aire();
    }
    return somme;
}

let cercles = [Cercle { rayon: 1.0 }, Cercle { rayon: 2.0 }];
print("Aire totale : {total(cercles)}");
```

```text
Aire totale : 15.70795
```

## Sommaire

- [Démarrer](#démarrer)
- [Ce qui est fait](#ce-qui-est-fait)
- [Le langage en exemples](#le-langage-en-exemples)
- [Projets et paquets](#projets-et-paquets)
- [Exécutables](#exécutables)
- [Les commandes](#les-commandes)
- [VS Code](#vs-code)
- [Documentation](#documentation)
- [Contribuer](#contribuer)
- [Licence](#licence)

## Démarrer

Linux et macOS :

```sh
curl -fsSL https://github.com/Mudiambat13/brique/releases/latest/download/install.sh | sh
```

Windows, dans PowerShell :

```powershell
irm https://github.com/Mudiambat13/brique/releases/latest/download/install.ps1 | iex
```

Puis, dans un nouveau terminal :

```sh
stone new bonjour
cd bonjour
brique run
```

Pas à pas pour Linux, macOS et Windows : [Installer BRIQUE](docs/fr/installation.md).

## Ce qui est fait

| Domaine | État |
|---|---|
| Analyse, vérification des types | ✅ |
| Bytecode, vérificateur, optimiseur, machine virtuelle | ✅ |
| Fonctions, modules, constantes, fermetures | ✅ |
| Structures, enums, méthodes, `match` | ✅ |
| Traits et génériques | ✅ pas encore de trait sur un type générique |
| Listes, dictionnaires, ensembles, tuples | ✅ |
| `Result`, `Option` et `?` | ✅ |
| Tâches `async` coopératives | ✅ un seul fil ; ni minuteurs ni canaux |
| Appels C | ✅ nombres seulement |
| Bibliothèque standard | 🟡 textes, listes, maths, fichiers, dossiers, processus, temps, TCP, UDP, HTTP, JSON, SQLite, et `https` pour interroger |
| Code natif et exécutables | 🟡 tout le langage ; compilation croisée vers Windows seulement |
| Paquets (Stone) | ✅ locaux, git, et par leur nom grâce à un index |
| Serveur de langage | ✅ erreurs, complétion, survol, définitions, utilisations, renommage, plan, mise en forme |
| Parallélisme | ❌ prévu |

## Le langage en exemples

### Variables et types

`let` ne change pas, `var` peut changer. Les types sont déduits quand c'est
possible, et il n'y a aucune conversion cachée.

```rust bq
let langage: String = "BRIQUE";  // non modifiable, avec son type
var compteur = 20;               // modifiable, type déduit

compteur += 1;
compteur *= 2;

print("{langage} : {compteur}");
```

```text
BRIQUE : 42
```

### Fonctions et boucles

```rust bq
fn factorielle(n: Int) -> Int {
    if n <= 1 {
        return 1;
    }

    return n * factorielle(n - 1);
}

for i in 1..6 {
    print(factorielle(i));
}
```

```text
1
2
6
24
120
```

### Collections

Ce sont des valeurs : une copie ne change jamais avec l'original.

```rust bq
// Liste
var nombres = [5, 2, 8, 1];
push(nombres, 10);
print(sort(nombres));

// Dictionnaire
var ages = {"Ada": 36};
ages["Alan"] = 41;
print(ages);

// Ensemble et tuple
print({3, 1, 3});
print(("BRIQUE", 2027));
```

```text
[1, 2, 5, 8, 10]
{"Ada": 36, "Alan": 41}
{1, 3}
("BRIQUE", 2027)
```

### Enums et `match`

`match` doit couvrir tous les cas.

```rust bq
enum Etat {
    Reussi(Int),
    Echoue
}

fn decrire(etat: Etat) -> String {
    return match etat {
        Etat::Reussi(n) => "Fini en {n} étapes",
        Etat::Echoue => "Échec",
    };
}

print(decrire(Etat::Reussi(3)));
print(decrire(Etat::Echoue));
```

```text
Fini en 3 étapes
Échec
```

### Fermetures

Une fermeture copie les variables locales qu'elle utilise.

```rust bq
fn ajouteur(n: Int) -> fn(Int) -> Int {
    return |x| x + n;
}

let prix = [12, 40, 7];

print(map(prix, ajouteur(5)));
print(filter(prix, |p| p > 10));
print(fold(prix, 0, |total, p| total + p));
```

```text
[17, 45, 12]
[12, 40]
59
```

### Les erreurs sont des valeurs

`Result` et `Option` remplacent les exceptions et `null`. `?` renvoie aussitôt
l'échec.

```rust bq
fn somme(a: String, b: String) -> Result<Int, String> {
    return Ok(parse_int(a)? + parse_int(b)?);
}

print(somme("40", "2"));
print(somme("40", "deux"));
```

```text
Ok(42)
Err("cannot parse \"deux\" as Int")
```

### Tâches

```rust bq
async fn double(n: Int) -> Int {
    return n * 2;
}

let tache = double(21);
print("commencé");
print(await tache);
```

```text
commencé
42
```

Tout est décrit dans la [référence du langage](docs/fr/langage.md).

### Fichiers, programmes et temps

```rust bq
let path = path_join("docs", "rapport.txt");
print("{path_name(path)}, {path_extension(path)}");

let day = unwrap(parse_date("2026-12-31"));
print(format_date(day + 24 * 3600 * 1000));

let start = clock();
sleep(10);
print(clock() - start >= 10);
```

```text
rapport.txt, txt
2027-01-01T00:00:00Z
true
```

Un programme peut aussi lire et changer des fichiers et des dossiers, recevoir des
arguments et lancer d'autres programmes ; c'est celui qui le lance qui donne la
permission. [`examples/notes.bq`](examples/notes.bq) en est un complet :

```sh
brique run --allow-fs examples/notes.bq add acheter des briques
brique run --allow-fs examples/notes.bq list
```

### Réseau

```rust bq
let page = "http://brique.example/bonjour?nom=Ada+Lovelace";
match url_parse(page) {
    Ok((schema, hote, port, chemin, parametres)) => {
        print("{hote}, {port}, {chemin}");
        print(url_query(parametres)["nom"]);
    }
    Err(raison) => { print(raison); }
}
```

```text
brique.example, 80, /bonjour
Ada Lovelace
```

`http_get` et `http_request` interrogent d'autres serveurs ; `tcp_listen`,
`http_read` et `http_reply` en font un, et `await http_read(visiteur)` le laisse
répondre aux autres pendant ce temps. `https` marche pour interroger d'autres
serveurs, pas pour en être un.
[`examples/server.bq`](examples/server.bq) est un petit
site web :

```sh
brique run --allow-net examples/server.bq    # puis ouvrez http://127.0.0.1:8080
```

La plupart des services en ligne répondent en JSON. C'est un `enum` comme un autre :
`match` marche dessus, et des fonctions vont droit à une valeur.

```rust bq
fn temperature(reponse: String) -> Result<Float, String> {
    let meteo = json_parse(reponse)?;
    return json_float(meteo, "maintenant.temperature");
}

print(temperature("{{\"maintenant\": {{\"temperature\": 27.5}}}}"));
print(temperature("{{\"maintenant\": {{}}}}"));

let commande = Json::Object({"article": Json::Text("brique"), "nombre": Json::Int(200)});
print(json_text(commande));
```

```text
Ok(27.5)
Err("`maintenant` has no `temperature`")
{"article":"brique","nombre":200}
```

[`examples/weather.bq`](examples/weather.bq) demande la météo à un vrai service :

```sh
brique run --allow-net examples/weather.bq Kinshasa
```

SQLite est dans BRIQUE : rien à installer, et une base de données est un seul fichier.
Chaque `?` prend la valeur suivante : personne ne peut glisser son propre SQL dans une
valeur. À lancer avec `--allow-fs`.

```rust bq
fn boutique() -> Result<Int, String> {
    let db = sqlite_open(":memory:")?;
    sqlite_run(db, "CREATE TABLE fruits (nom TEXT, prix INTEGER)", [])?;
    let ajout = "INSERT INTO fruits VALUES (?, ?)";
    sqlite_run(db, ajout, [Json::Text("mangue"), Json::Int(500)])?;
    sqlite_run(db, ajout, [Json::Text("avocat"), Json::Int(300)])?;
    for ligne in sqlite_query(db, "SELECT nom FROM fruits WHERE prix < ?", [Json::Int(400)])? {
        print(json_string(ligne["nom"], "")?);
    }
    return Ok(0);
}

print(boutique());
```

```text
avocat
Ok(0)
```

[`examples/contacts.bq`](examples/contacts.bq) garde des personnes dans un fichier :

```sh
brique run --allow-fs examples/contacts.bq add Alice 0991234567
brique run --allow-fs examples/contacts.bq find ali
```

## Projets et paquets

<p align="center">
  <img src="assets/stone-banner.svg" alt="Stone, le gestionnaire de paquets de BRIQUE" width="100%">
</p>

```sh
stone new mon-app
cd mon-app
brique run
```

**Stone** trouve les paquets par leur nom dans un
[index](https://github.com/Mudiambat13/stone-index), et les prend aussi dans un dossier
ou dans n'importe quel dépôt git :

```sh
# par son nom
stone search couleur
stone add couleurs

# un dossier
stone add geometrie --path ../geometrie

# un dépôt git
stone add couleurs --git https://example.org/couleurs.git --tag v1.0.0
```

`brique.lock` garde les commits exacts et leurs empreintes, vérifiées à chaque
compilation. Plus de détails : [Stone](docs/fr/stone.md).

## Exécutables

```sh
brique build --release
./build/mon-app
```

L'exécutable marche sans BRIQUE. Ajoutez `--allow-fs` si le
programme utilise des fichiers, et de même `--allow-env`, `--allow-run`,
`--allow-net` ou `--allow-ffi`. Sous Linux et macOS, il faut
un compilateur C (`gcc` ou `clang`) ; sous Windows, rien de plus. Plus de détails : [Le code natif](docs/fr/natif.md).

## Les commandes

| Commande | Effet |
|---|---|
| `brique run [fichier]` | compile et exécute ; `--native` utilise le code machine |
| `brique check [fichier]` | vérifie sans exécuter |
| `brique build [fichier]` | fait un exécutable ; `--release` l'optimise |
| `brique target add windows` | sur Linux et macOS, permet `build --target windows` |
| `brique clean` | supprime l'exécutable du projet |
| `brique compile [fichier]` | écrit le bytecode vérifié (`.bbc`) |
| `brique test [chemins]` | lance les tests |
| `brique fmt [chemins]` | met en forme ; `--check` signale seulement |
| `brique doc [fichier]` | écrit la documentation à partir des commentaires `///` |
| `brique repl` | session interactive |
| `brique lsp` | serveur de langage |
| `brique debug` | débogueur pour les éditeurs |
| `stone new`, `init` | crée un projet ; `--lib` pour une bibliothèque |
| `stone add`, `remove` | change les dépendances |
| `stone install`, `update` | télécharge les dépendances |

Options de `run` : `--allow-fs` (fichiers), `--allow-env` (variables
d'environnement), `--allow-run` (autres programmes), `--allow-net` (réseau), `--allow-ffi` (appels C),
`--max-steps N`, `--max-depth N`, `--max-memory N` (Mio). Ce qui suit le fichier va au programme. `brique help` et `stone help` donnent les
détails.

| Code de sortie | Sens |
|---|---|
| 0 | réussite |
| 1 | erreur de compilation |
| 2 | mauvaise commande |
| 3 | erreur à l'exécution |
| 4 | erreur de fichier ou de paquet |
| 5 | bytecode invalide |
| 6 | impossible en code natif |

## VS Code

![Un programme BRIQUE dans VS Code, avec une erreur soulignée](docs/images/vscode.png)

`F9` puis `F5` arrêtent un programme sur une ligne et montrent ses variables :

![Un programme arrêté sur une ligne, avec ses variables](docs/images/vscode-debug.png)

L'extension colore les fichiers `.bq`, montre les erreurs pendant que vous écrivez,
complète les noms, et donne les types et les définitions. [Guide d'installation](docs/fr/vscode.md).

## Documentation

- **[Apprendre BRIQUE pas à pas](docs/fr/tutoriel.md)**, sans rien connaître à la programmation
- [Installer BRIQUE](docs/fr/installation.md)
- [Installer l'extension VS Code](docs/fr/vscode.md)
- [La philosophie du langage](docs/fr/philosophie.md)
- [Les exemples](examples/README.md)
- [Référence du langage](docs/fr/langage.md)
- [Bibliothèque standard](docs/fr/bibliotheque.md)
- [Stone, le gestionnaire de paquets](docs/fr/stone.md)
- [Le code natif](docs/fr/natif.md)
- [L'architecture](docs/fr/architecture.md)
- [Conformité au cahier des charges](docs/conformite.md)

## Contribuer

Les règles sont dans [CONTRIBUTING.md](CONTRIBUTING.md) (en anglais). Avant de
proposer un changement :

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Licence

MIT. Voir [LICENSE-MIT](LICENSE-MIT).

---

<p align="center"><strong>BRIQUE</strong> — Construit avec Rust, pour une nouvelle génération de logiciels.</p>
