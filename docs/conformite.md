# Conformité au cahier des charges

État au 31 décembre 2026. Référence :
[cahier des charges](specification/cahier-des-charges.txt).

✅ fait · 🟡 partiel · ❌ absent · ⚠️ contredit le cahier

## Écarts corrigés depuis le 28 décembre

Du code écrit d'après le cahier échouait, ou se comportait autrement :

| § | Le cahier montre | Aujourd'hui |
|---|---|---|
| 6.6 | `"Hello, {name}"` | ✅ interpolation (`{{` affiche une accolade) |
| 6.9 | `Ok(v) => print(v),` | ✅ branche sans bloc acceptée |
| 6.11 | `import collections.List;` | ✅ `a.b` et `a::b`, modules standard reconnus |
| 10 | variables globales | ✅ les fonctions du fichier principal les voient |
| 13 | `edition` et `[dependencies]` dans `brique.toml` | ✅ accepté |
| 17 | accès aux fichiers contrôlé | ✅ refusé sans `--allow-fs` |

## Ajouté depuis le 29 décembre

| Ajout | Exemple |
|---|---|
| Constantes | `const MAX = 10 * 2;` |
| Méthodes et fonctions associées | `impl Point { fn norm(self) -> Int { .. } }` |
| `Option` | `Some(1)`, `None`, `?`, `match` |
| Traits | `impl Shape for Circle { .. }`, `List<Shape>` |
| Génériques | `struct Pair<A, B>`, `fn f<T: Shape>(..)` |
| Exécutables | `brique build --release` |
| Types numériques et caractères | `let b: UInt8 = 200;`, `'é'` |
| Paquets (Stone) | `stone add geo --path ../geo` |

Incompatibilité : `Option` ne peut plus nommer un type à vous. `const`, `impl`
et `trait` sont désormais des mots-clés actifs ; aucun mot ne reste réservé.

## Sections 3 à 5 : décisions, dépôt, architecture

| Exigence | État | Remarque |
|---|---|---|
| Rust, Cargo, monorepo, `.bq`, `.bbc`, CLI `brique` | ✅ | |
| Typage statique avec inférence, VM, UTF-8 | ✅ | |
| Cranelift | 🟡 | JIT et exécutables ; compilation croisée vers Windows seulement |
| BRIQUE IR | ❌ | HIR typé → bytecode directement ; l'optimiseur travaille sur le bytecode |
| Crates demandées | 🟡 | manquent `ir`, `codegen` (remplacé par `native`), `stdlib` (dans `values`), `project` et `package` (dans `stone`), `test` ; en plus : `native`, `values`, `ffi`, `doc`, `lsp` |
| Dossiers `compiler/`, `stdlib/`, `benchmarks/`, `tools/` | 🟡 | `benchmarks/` seulement |
| `docs/` : compiler, standard-library, package-manager, tutorials, syntax | ❌ | |
| `LICENSE-APACHE` | ❌ | licence MIT seule, à votre demande |
| Dépendances entre crates (AST sans VM, lexer sans driver) | ✅ | |
| Un seul vérificateur de types pour les deux backends | ✅ | |
| Mêmes résultats VM et natif | ✅ | tests différentiels sur tout le langage |

## Section 6 : langage

| Exigence | État | Remarque |
|---|---|---|
| `let`, `var`, inférence, initialisation obligatoire | ✅ | |
| Variables globales | ✅ | lisibles depuis le fichier principal ; refusé aux modules, qui reçoivent des paramètres : un choix |
| `const` | ✅ | `Int`, `Float`, `Bool`, `String`, calculées à la compilation |
| `Int`, `Float64`, `Bool`, `String`, `Unit` | ✅ | dépassement d'entier = erreur |
| `UInt`, `Int8` à `Int64`, `UInt8` à `UInt64`, `Float32`, `Char`, `Byte` | ✅ | `Int64`, `UInt64` et `Byte` sont d'autres noms de `Int`, `UInt` et `UInt8` |
| `List`, `Map`, `Set`, tuples | ✅ | |
| Itérateurs | ✅ | `Iter<T>`, paresseux |
| `Array` | ❌ | |
| `if`/`else if`, `for`, `while`, `loop`, `break`, `continue` | ✅ | |
| Fonctions, retours, récursion | ✅ | |
| Fonctions génériques | ✅ | types déduits, jamais écrits à l'appel |
| Fermetures | ✅ | copie des variables locales ; pas de récursion sans nom ; `map`, `filter`, `fold`, `any`, `all`, `count`, `position`, `first_where`, `sort_by` |
| Surcharge | ❌ | facultative dans le cahier des charges |
| Structures : construction et champs | ✅ | |
| Méthodes | ✅ | |
| `impl` | ✅ | sur les structures et les enums |
| `trait` | ✅ | méthodes par défaut, utilisable comme type ; sans méthodes `async` ni fonctions associées |
| `match` exhaustif | ✅ | |
| `Result`, `Ok`, `Err`, `?` | ✅ | |
| `Option`, `Some`, `None` | ✅ | |
| Modules et visibilité `pub` | ✅ | les modules standard s'importent, mais leurs fonctions restent sans préfixe (`sqrt`, pas `math.sqrt`) |
| `async`/`await` | ✅ | tâches coopératives, annulation avec `cancel` ; les tâches inachevées sont abandonnées à la fin |

## Sections 7 à 10 : grammaire, types, mémoire, VM

| Exigence | État | Remarque |
|---|---|---|
| EBNF, parseur de Pratt, reprise après erreur | ✅ | génériques compris |
| Inférence, annotations, signatures, retours, portées, exhaustivité | ✅ | |
| Aucune conversion implicite | ✅ | `1 + 2.0` est refusé ; seule exception, spécifiée : d’un type vers un trait qu’il implémente |
| Types génériques | ✅ | structures et enums ; pas encore de trait implémenté sur un type générique |
| Contraintes génériques | ✅ | `T: Forme + Autre`, sur les fonctions et les blocs `impl` |
| Constantes de compilation | ✅ | pas d’appels de fonctions dans une constante |
| Sûreté face à `null` | ✅ | pas de `null` ; l'absence s'écrit `Option` |
| `unsafe` isolé, commenté et testé | ✅ | trois crates |
| Pile, cadres, appels, erreurs, lignes sources, limites | ✅ | |
| Format : en-tête, version, constantes, fonctions | ✅ | |
| Vérification avant exécution | ✅ | essai du 31 décembre : 12 000 `.bbc` altérés, aucun plantage |

## Section 11 : compilation native

| Exigence | État | Remarque |
|---|---|---|
| Cranelift, appels de fonctions, fonctions du runtime | ✅ | tout le langage |
| Fichiers objets, édition de liens, exécutables | ✅ | testés en les lançant, sous Linux, macOS et Windows ; il faut `cc`, sauf sous Windows |
| `brique build`, `--release` | ✅ | `--allow-fs` donne accès aux fichiers |
| `--target` | 🟡 | le système où tourne `brique`, ou Windows |
| Niveaux d'optimisation | ✅ | deux : sans, et `--release` |
| Informations de débogage | 🟡 | dans la VM (`brique debug`), pas dans le code natif |

## Sections 12 et 13 : CLI et Stone

Le gestionnaire de paquets, appelé BPM dans le cahier, s'appelle **Stone**, avec
sa propre commande `stone`. `brique add` et `brique remove`, prévues par le
cahier, marchent aussi.

| Exigence | État | Remarque |
|---|---|---|
| `run`, `check`, `test`, `fmt`, `repl`, `doc`, `version`, `help` | ✅ | en plus : `init`, `compile`, `lsp` |
| `new`, `add`, `remove` | ✅ | en plus : `install`, `update` |
| `build`, `clean` | ✅ | voir la section 11 |
| Aide claire, codes de sortie stables | ✅ | 0 à 6 |
| Stone : installation, retrait, contraintes de version | ✅ | une seule version de chaque paquet par programme |
| Stone : dépendances locales et Git | ✅ | Git passe par la commande `git` |
| Stone : lockfile, intégrité, reproductibilité | ✅ | commit exact et SHA-256 ; pas de somme pour un dossier local, fait pour être modifié |
| Stone : registre, publication | 🟡 | un index de noms (`stone-index`), sans toucher au format des paquets ; la publication passe par GitHub |

## Section 14 : bibliothèque standard

| Module | État | Manque |
|---|---|---|
| Core | ✅ | les autres types numériques sont comptés au §6 |
| Collections | ✅ | |
| Math | ✅ | |
| Strings | ✅ | |
| IO | ✅ | |
| Filesystem | ✅ | |
| Networking | ✅ | |
| Concurrency | ✅ | threads sous forme de travailleurs isolés qui s’échangent des textes ; ni mémoire partagée ni verrous |
| System | ✅ | |

## Section 15 : outils

| Outil | État | Remarque |
|---|---|---|
| REPL, formateur, lanceur de tests, générateur de doc | ✅ | REPL sans historique |
| LSP | ✅ | diagnostics, complétion, survol, définitions, références, renommage, plan, mise en forme |
| Extension VS Code, coloration | 🟡 | passe par `brique lsp` ; essayée dans VS Code (code-server) ; pas dans la boutique |
| Autocomplétion, aller à la définition, références | ✅ | |
| Débogage | 🟡 | points d'arrêt, pas à pas, conditions, variables, erreurs ; pas le code natif |

## Sections 16 et 17 : tests et sécurité

| Exigence | État | Remarque |
|---|---|---|
| Unitaires, intégration, VM, natif, différentiels, régression | ✅ | |
| `fmt`, `clippy -D warnings`, `cargo test` | ✅ | |
| Tests de propriétés, benchmarks | ✅ | programmes au hasard comparés à un interpréteur de référence, VM et natif (`proptest`) ; `benchmarks/` |
| CI Windows, Linux, macOS | ✅ | les trois passent depuis le 31 décembre |
| Sources et bytecode malformés | ✅ | essai du 31 décembre : 16 000 sources mutées, aucun plantage |
| Limites de ressources | ✅ | instructions, appels, textes, listes, tâches et mémoire (`--max-memory`) ; la mémoire prise par du code C n'est pas comptée |
| Accès aux fichiers contrôlé | ✅ | `--allow-fs`, tout ou rien |
| FFI fermé par défaut, pas de scripts de build | ✅ | `--allow-ffi` |
| Intégrité des dépendances | ✅ | un paquet Git modifié est refusé avant la compilation |

## Section 18 : documentation

✅ README, CHANGELOG, CONTRIBUTING, SECURITY, référence du langage, architecture,
VM, code natif et Stone existent. En français : présentation, installation,
extension VS Code, référence du langage, Stone, code natif, architecture et
philosophie du langage (aussi en anglais). Les exemples complets sont listés dans
[`examples/README.md`](../examples/README.md).

## Sections 19 et 20 : jalons et Git

Le cahier ne considère un jalon terminé que lorsque ses tests d'acceptation
passent. Les tags 0.5.0 à 0.24.0 couvrent des périmètres réduits.

| Jalon | État | Manque |
|---|---|---|
| 0.1.0 à 0.4.0 | ✅ | les tags v0.1.0 à v0.3.0 |
| 0.5.0 Modules | ✅ | |
| 0.6.0 IR typée | 🟡 | BRIQUE IR |
| 0.7.0 Natif | 🟡 | cibles autres que Windows et le système courant |
| 0.8.0 Outils | ✅ | |
| 0.9.0 Runtime | ✅ | |
| 1.0.0 Stable | ❌ | spécification figée, politique de compatibilité |

- ✅ Commits conventionnels, aucun artefact de build versionné.
- ⚠️ Branche principale `main` ; pas de branche `develop`.

## Ordre proposé

1. 0.24.0 : plafond de mémoire.
2. Avant la 1.0.0 : BRIQUE IR, spécification figée et
   politique de compatibilité.
