# L'architecture

[Documentation en français](README.md) · [English](../architecture/overview.md)

```
source ─lex─▶ jetons ─parse─▶ AST ─check─▶ HIR typé ─emit─▶ Module
                                                              │
                                              encode ◀─┐      ▼
                                       octets .bbc ────┴▶ decode ─▶ verify ─▶ VerifiedModule ─▶ VM
```

| Crate | Rôle | Dépend de |
|---|---|---|
| `brique-diagnostics` | `Span`, `Diagnostic`, `SourceFile`, affichage des erreurs | — |
| `brique-ast` | les types de l'arbre syntaxique | diagnostics |
| `brique-lexer` | l'analyseur lexical, qui accepte n'importe quel texte | diagnostics |
| `brique-parser` | analyseur de Pratt, reprise après erreur, limites d'imbrication | ast, lexer |
| `brique-types` | l'énumération `Type` | — |
| `brique-semantics` | portées, inférence, vérification des types, HIR typé | ast, types |
| `brique-bytecode` | `Op`, `Module`, format `.bbc`, vérificateur | — |
| `brique-vm` | la machine virtuelle de référence, les limites | bytecode, values |
| `brique-stone` | manifeste, contraintes de version, verrouillage, résolution et téléchargement des paquets | lexer |
| `brique-compiler` | du HIR au bytecode, enchaînement des étapes | tous ceux d'au-dessus |
| `brique-ffi` | trouve et appelle les fonctions C (`libloading`) ; contient de l'`unsafe` (`call.rs`) | types |
| `brique-tls` | connexions chiffrées, avec rustls | rien |
| `brique-values` | valeurs, affichage, comparaison et fonctions intégrées, communs à la machine virtuelle et au code natif | types |
| `brique-runtime` | ce qu'appellent les programmes compilés ; aussi construit en bibliothèque statique, liée aux exécutables ; `unsafe` | types, values |
| `brique-native` | du HIR au code machine avec Cranelift ; `unsafe` limité à `ffi.rs` | semantics, runtime, ffi, vm (limites) |
| `brique-cli` | les commandes `brique` et `stone` | compiler, vm, bytecode, native (facultatif) |

Ces dépendances imposent des règles : l'AST et le bytecode ne savent rien de la
machine virtuelle ; l'analyseur lexical ne sait rien des commandes ; les
générateurs de code reçoivent un HIR typé et ne décident d'aucun type. Seul
`verify` peut construire un `VerifiedModule`, et `vm::run` n'accepte rien
d'autre : du bytecode non vérifié ne peut pas être exécuté.

Le code natif part du HIR typé, pas du bytecode. Il doit se comporter comme la
machine virtuelle, qui reste la référence ; les programmes de `tests/` le
vérifient.

Dans le code compilé, un nombre est dans un registre, et toute autre valeur dans
une boîte qui a un seul propriétaire : une variable, ou une valeur temporaire du
calcul en cours. Transmettre une valeur donne la boîte ou en fait une autre, ce
qui ne copie qu'un compteur de références ; modifier une valeur la copie d'abord
si elle est partagée, comme dans la machine virtuelle. Une boîte est libérée
quand sa variable est remplacée ou quand la fonction se termine. Après une
erreur à l'exécution, rien n'est libéré, puisque le programme s'arrête.
