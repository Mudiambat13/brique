# Conformité au cahier des charges

État au 28 décembre 2026. Référence :
[cahier des charges](specification/cahier-des-charges.txt).

✅ fait · 🟡 partiel · ❌ absent · ⚠️ contredit le cahier

## Écarts à traiter en premier

Du code écrit d'après le cahier échoue, ou se comporte autrement :

| § | Le cahier montre | Aujourd'hui |
|---|---|---|
| 6.6 | `"Hello, {name}"` | ⚠️ s'affiche littéralement, **sans erreur** |
| 6.9 | `Ok(v) => print(v),` | ⚠️ refusé en instruction : il faut un bloc `{ }` (la forme expression marche) |
| 6.11 | `import collections.List;` | ⚠️ refusé : la syntaxe est `a::b` |
| 10 | variables globales | ❌ une fonction ne voit pas un `let` du niveau principal |
| 13 | `edition` et `[dependencies]` dans `brique.toml` | ⚠️ le manifeste du cahier est rejeté |

## Sections 3 à 5 : décisions, dépôt, architecture

| Exigence | État | Remarque |
|---|---|---|
| Rust, Cargo, monorepo, `.bq`, `.bbc`, CLI `brique` | ✅ | |
| Typage statique avec inférence, VM, UTF-8 | ✅ | |
| Cranelift | 🟡 | exécution JIT seulement |
| BRIQUE IR | ❌ | HIR typé → bytecode directement ; l'optimiseur travaille sur le bytecode |
| Crates demandées | 🟡 | manquent `ir`, `codegen` (remplacé par `native`), `runtime`, `stdlib`, `project`, `package`, `test` ; en plus : `native`, `ffi`, `doc`, `lsp` |
| Dossiers `compiler/`, `stdlib/`, `benchmarks/`, `tools/` | ❌ | |
| `docs/` : compiler, standard-library, package-manager, tutorials, syntax | ❌ | |
| `LICENSE-APACHE` | ❌ | licence MIT seule, à votre demande |
| Dépendances entre crates (AST sans VM, lexer sans driver) | ✅ | |
| Un seul vérificateur de types pour les deux backends | ✅ | |
| Mêmes résultats VM et natif | ✅ | tests différentiels sur le sous-ensemble scalaire |

## Section 6 : langage

| Exigence | État | Remarque |
|---|---|---|
| `let`, `var`, inférence, initialisation obligatoire | ✅ | |
| `const` | ❌ | mot réservé |
| `Int`, `Float64`, `Bool`, `String`, `Unit` | ✅ | dépassement d'entier = erreur |
| `UInt`, `Int8` à `Int64`, `UInt8` à `UInt64`, `Float32`, `Char`, `Byte` | ❌ | |
| `List`, `Map`, `Set`, tuples | ✅ | |
| `Array`, itérateurs | ❌ | |
| `if`/`else if`, `for`, `while`, `loop`, `break`, `continue` | ✅ | |
| Fonctions, retours, récursion | ✅ | |
| Fonctions génériques, fermetures, surcharge | ❌ | surcharge facultative, fermetures prévues plus tard |
| Structures : construction et champs | ✅ | |
| Méthodes | ❌ | |
| `trait`, `impl` | ❌ | mots réservés |
| `match` exhaustif | ✅ | |
| `Result`, `Ok`, `Err`, `?` | ✅ | |
| `Option`, `Some`, `None` | ❌ | |
| Modules et visibilité `pub` | ✅ | aucun module standard : `import math;` échoue, les fonctions sont globales |
| `async`/`await` | 🟡 | tâches coopératives ; pas d'annulation explicite, les tâches inachevées sont abandonnées à la fin |

## Sections 7 à 10 : grammaire, types, mémoire, VM

| Exigence | État | Remarque |
|---|---|---|
| EBNF, parseur de Pratt, reprise après erreur | ✅ | sans génériques ni traits |
| Inférence, annotations, signatures, retours, portées, exhaustivité | ✅ | |
| Aucune conversion implicite | ✅ | `1 + 2.0` est refusé |
| Types génériques | 🟡 | conteneurs intégrés et `Result` seulement |
| Contraintes génériques, constantes de compilation | ❌ | |
| Sûreté face à `null` | 🟡 | pas de `null`, mais pas d'`Option` |
| `unsafe` isolé, commenté et testé | ✅ | deux crates |
| Pile, cadres, appels, erreurs, lignes sources, limites | ✅ | |
| Format : en-tête, version, constantes, fonctions | ✅ | |
| Vérification avant exécution | ✅ | essai ponctuel : 1 797 `.bbc` altérés, aucun plantage |

## Section 11 : compilation native

| Exigence | État |
|---|---|
| Cranelift, appels de fonctions, fonctions du runtime | 🟡 `run --native`, scalaires et chaînes |
| Fichiers objets, édition de liens, exécutables | ❌ |
| `brique build`, `--release`, `--target` | ❌ |
| Niveaux d'optimisation, informations de débogage | ❌ |

## Sections 12 et 13 : CLI et BPM

| Exigence | État | Remarque |
|---|---|---|
| `run`, `check`, `test`, `fmt`, `repl`, `doc`, `version`, `help` | ✅ | en plus : `init`, `compile`, `lsp` |
| `new`, `build`, `clean`, `add`, `remove` | ❌ | `init` couvre une partie de `new` |
| Aide claire, codes de sortie stables | ✅ | 0 à 6 |
| BPM : installation, versions, lockfile, dépendances, intégrité, publication | ❌ | rien n'est commencé |

## Section 14 : bibliothèque standard

| Module | État | Manque |
|---|---|---|
| Core | 🟡 | `Option` |
| Collections | 🟡 | itérateurs, `map`/`filter` |
| Math | 🟡 | constantes |
| Strings | 🟡 | formatage et interpolation |
| IO | ✅ | |
| Filesystem | 🟡 | dossiers, chemins, suppression |
| Networking | ❌ | tout |
| Concurrency | 🟡 | threads, synchronisation |
| System | ❌ | environnement, processus, système |

## Section 15 : outils

| Outil | État | Remarque |
|---|---|---|
| REPL, formateur, lanceur de tests, générateur de doc | ✅ | REPL sans historique |
| LSP | 🟡 | diagnostics seulement |
| Extension VS Code, coloration | 🟡 | passe par `brique lsp` ; pas essayée dans VS Code |
| Autocomplétion, aller à la définition, références, débogage | ❌ | |

## Sections 16 et 17 : tests et sécurité

| Exigence | État | Remarque |
|---|---|---|
| Unitaires, intégration, VM, natif, différentiels, régression | ✅ | |
| `fmt`, `clippy -D warnings`, `cargo test` | ✅ | sous Linux |
| Tests de propriétés, benchmarks | ❌ | |
| CI Windows, Linux, macOS | 🟡 | écrite, **pas encore vérifiée** (ce dépôt n'a pas de distant) |
| Sources et bytecode malformés | ✅ | |
| Limites de ressources | 🟡 | mémoire totale non plafonnée |
| Accès aux fichiers contrôlé | ❌ | un programme peut lire et écraser vos fichiers |
| FFI fermé par défaut, pas de scripts de build | ✅ | `--allow-ffi` |
| Intégrité des dépendances | ❌ | pas de dépendances |

## Section 18 : documentation

🟡 README, CHANGELOG, CONTRIBUTING, SECURITY, référence du langage,
architecture et VM existent. Manquent : philosophie du langage, pages dédiées
(backend natif, bibliothèque standard, gestionnaire de paquets) et exemples
complets (`examples/` ne contient que `hello.bq`).

## Sections 19 et 20 : jalons et Git

Le cahier ne considère un jalon terminé que lorsque ses tests d'acceptation
passent. Les tags 0.5.0 à 0.9.0 couvrent des périmètres réduits.

| Jalon | État | Manque |
|---|---|---|
| 0.1.0 à 0.4.0 | ✅ | les tags v0.1.0 à v0.3.0 |
| 0.5.0 Modules | 🟡 | lockfile |
| 0.6.0 IR typée | 🟡 | BRIQUE IR, analyse du code mort |
| 0.7.0 Natif | 🟡 | objets, liaison, cibles |
| 0.8.0 Outils | 🟡 | LSP complet |
| 0.9.0 Runtime | 🟡 | réseau, parallélisme |
| 1.0.0 Stable | ❌ | spécification figée, binaires, politique de compatibilité |

- ✅ Commits conventionnels, aucun artefact de build versionné.
- ⚠️ Branche principale `main` ; pas de branche `develop`.

## Ordre proposé

1. Les écarts du premier tableau, en commençant par l'interpolation.
2. Le cœur du langage : `const`, méthodes et `impl`, `Option`, traits,
   génériques.
3. BPM, puis les exécutables natifs.
