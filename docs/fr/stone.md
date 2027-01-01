<p align="center">
  <img src="../../assets/stone-banner.svg" alt="Stone, le gestionnaire de paquets de BRIQUE" width="100%">
</p>

# Stone, le gestionnaire de paquets

[Documentation en français](README.md) · [English](../stone.md)

## Le manifeste : `brique.toml`

```toml
[package]
name = "mon-app"
version = "0.1.0"
edition = "2027"

[dependencies]
geometrie = { path = "../geometrie", version = "^1.2" }
couleurs = { git = "https://example.org/couleurs.git", tag = "v1.0.0" }
```

Chaque dépendance s'écrit sur une ligne. Son nom doit être le `name` du paquet
qui se trouve à cet endroit.

| Clé | Sens |
|---|---|
| `path` | un dossier, relatif à ce fichier, écrit avec des `/` |
| `git` | une adresse `https://`, `ssh://` ou `file://` |
| `tag`, `branch`, `rev` | quel commit du dépôt ; une seule de ces clés (par défaut : la branche principale) |
| `version` | une contrainte que la version du paquet doit respecter |

Les contraintes, séparées par des virgules s'il y en a plusieurs :

| Écrit | Accepte |
|---|---|
| `1.2.3` ou `^1.2.3` | de 1.2.3 à 2.0.0 exclue (`^0.2.3` : jusqu'à 0.3.0) |
| `~1.2.3` | de 1.2.3 à 1.3.0 exclue |
| `=1.2.3` | cette version |
| `>=1.2, <3` | les deux bornes |
| `*` | n'importe laquelle |

## Les commandes

| Commande | Effet |
|---|---|
| `stone new [--lib] DOSSIER` | crée un projet |
| `stone add NOM` | ajoute un paquet connu de l'index, dans sa dernière version ; à refaire pour passer à une plus récente |
| `stone add NOM --path DOSSIER` ou `--git URL` | ajoute ou remplace une dépendance, et l'installe |
| `stone search [MOTS]` | cherche dans l'index |
| `stone publish` | vérifie votre bibliothèque et dit quoi ajouter à l'index |
| `stone remove NOM` | l'enlève |
| `stone install` | télécharge ce qui manque, écrit `brique.lock` |
| `stone update [NOM]` | de même, avec les commits les plus récents |

`add` et `remove` ne changent rien si le résultat est impossible à résoudre.
`run`, `check`, `test` et `compile` ne téléchargent et n'écrivent jamais de
paquet : ils demandent `stone install` quand il en manque un.

`brique add`, `remove`, `install`, `update`, `new` et `init` font la même chose
que les commandes `stone`. C'est `brique` qui exécute les programmes
(`brique run`).

## Une bibliothèque

Son fichier `src/lib.bq` est ce que donne `import geometrie;`, et
`import geometrie::formes;` donne `src/formes.bq`. Seul ce qui est `pub` est
utilisable. Une application peut aussi avoir un `lib.bq` à côté de son
`main.bq`.

## L'index

[stone-index](https://github.com/Mudiambat13/stone-index) est la liste des paquets
connus par leur nom : leur adresse, leurs versions et le commit exact de chacune.

```sh
stone search couleurs
stone add couleurs
stone add couleurs --version "~1.2"
```

`stone add` écrit l'adresse trouvée dans `brique.toml`. Ensuite, le projet n'a plus
besoin de l'index : `stone install` va droit au paquet. Si l'auteur a déplacé une
version publiée vers un autre commit, `stone add` la refuse.

### Publier un paquet

1. C'est une bibliothèque (`src/lib.bq`), dans un dépôt git public, avec
   `brique.toml` à la racine.
2. La première ligne de `src/lib.bq` dit à quoi elle sert :
   `//! Des couleurs pour le terminal.`
3. Donnez à la version son tag, et envoyez-le :

   ```sh
   git tag v1.0.0
   git push origin main v1.0.0
   ```

4. Lancez `stone publish`. Il vérifie tout cela, puis donne le texte à ajouter et la
   page où le proposer. Il n'envoie rien lui-même.

Une version publiée ne change plus : pour corriger, publiez la suivante. Une version
à éviter reçoit `withdrawn = "la raison"` dans l'index : `stone add` ne la choisit
plus, et les projets qui l'ont déjà la gardent.

`stone check-index DOSSIER` vérifie un index entier. La variable `STONE_INDEX` donne
l'adresse d'un autre index, par exemple celui d'une entreprise.

## La résolution

* Un paquet n'apparaît **qu'une fois** dans un programme. Si deux paquets le
  veulent à des endroits différents, ou si une contrainte de version n'est pas
  respectée, c'est une erreur : rien n'est choisi en silence.
* Les paquets ne peuvent pas dépendre les uns des autres en cercle.
* Les dépendances d'un paquet venu de git doivent venir de git.
* Au plus 256 paquets par programme.

## Le fichier de verrouillage : `brique.lock`

Ajoutez-le à git. Il note pour chaque paquet la version et l'endroit, et pour
git le commit exact et une empreinte SHA-256 de tous ses fichiers. Les mêmes
manifestes et le même `brique.lock` donnent les mêmes sources partout.

* Les paquets téléchargés sont dans `.brique/packages` (à ne pas ajouter à
  git). Leur empreinte est vérifiée **à chaque** compilation : un fichier
  modifié est refusé, et `stone install` le rétablit.
* Un paquet téléchargé de nouveau doit lui aussi avoir la bonne empreinte.
* Les paquets locaux (`path`) n'ont pas d'empreinte : ils sont faits pour être
  modifiés.

## La sécurité

* Installer un paquet n'exécute rien de son code. Il n'y a pas de script de
  construction.
* Une fois compilé, son code a les droits du programme : `--allow-fs` et
  `--allow-ffi` valent pour tous les paquets. Lisez ce dont vous dépendez.
* L'empreinte prouve que le paquet est celui qui a été verrouillé, pas que son
  auteur est digne de confiance.
* `git` doit être installé. Stone utilise vos identifiants, mais n'en demande
  jamais.

## Ce qui n'existe pas encore

Plusieurs versions d'un même paquet dans un
programme, les dépendances réservées au développement, et les paquets placés
dans un sous-dossier d'un dépôt.
