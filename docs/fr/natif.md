# Le code natif

[Documentation en français](README.md) · [English](../native.md)

`brique run --native fichier.bq` compile un programme en code machine avec
Cranelift et l'exécute aussitôt. `brique build` fait un exécutable.

## Ce qui est accepté

Tout le langage, avec une restriction : les tâches `async` demandent un
processeur x86-64 ou AArch64, ou Windows.

L'affichage et les erreurs à l'exécution (message, fonction, ligne) sont ceux de
la machine virtuelle, qui reste la référence ; les tests comparent les deux. Les
différences :

* la limite de `run --native` compte les tours de boucle et les appels, pas les
  instructions, et un exécutable n'a pas cette limite ;
* au plus 10 000 appels imbriqués ;
* une tâche a une pile de 64 Mo, et s'arrête avec `call stack too deep` quand
  elle est pleine. Il faut pour cela des milliers d'appels imbriqués de
  fonctions qui ont des centaines de variables. Une tâche commencée qui attend
  occupe environ 12 Ko.

Les nombres sont calculés dans les registres : le code qui les utilise est des
dizaines de fois plus rapide que sur la machine virtuelle. Les listes, les
textes et les structures sont les mêmes valeurs que celles de la machine
virtuelle, manipulées par des appels de fonctions : le gain y est plus faible.
Appeler une fermeture est plus lent qu'appeler une fonction nommée, car la
fermeture est copiée à chaque appel.

## Les exécutables

```sh
brique build hello.bq            # ./hello, à côté du fichier
brique build --release           # dans un projet : build/NOM, optimisé
brique clean                     # supprime l'exécutable du projet
```

Cranelift écrit un fichier objet, lié à un petit moteur d'exécution que `brique`
contient. Le résultat n'a besoin ni de BRIQUE ni des sources.

* Sous Linux et macOS, il faut un compilateur C : `cc`, ou celui que nomme la
  variable `CC`.
* Un exécutable a les codes de sortie de `brique run`.
* Ce qu'il peut faire se décide à la construction : les fichiers avec `--allow-fs`,
  les variables d'environnement avec `--allow-env`, les autres programmes avec
  `--allow-run`, le réseau avec `--allow-net`, les fonctions C avec `--allow-ffi`.
* S'il utilise `http_get` ou `http_request`, il contient aussi ce que demande `https`,
  soit environ 1,5 Mo de plus. Les bibliothèques d'un exécutable demandent qu'on donne
  leurs licences avec lui : elles sont dans `THIRD-PARTY.txt`, dans les archives de
  BRIQUE. Une bibliothèque
  est cherchée au premier appel d'une de ses fonctions.
* `--target` accepte le système pour lequel `brique` a été construit, et
  `windows` (voir plus bas). Il n'y a pas d'informations de débogage.
* Sous Windows, il ne faut rien de plus : `brique` contient un programme complet, et
  ajoute le code machine à une copie. Le `.exe` ne dépend que de Windows. Comme il
  n'est pas signé, Windows peut afficher un avertissement s'il a été téléchargé.
* Testé sous Linux, macOS et Windows.

## Des programmes Windows depuis Linux ou macOS

```text
brique target add windows                 # une fois par version de brique
brique build hello.bq --target windows    # hello.exe
```

`target add` télécharge, avec `curl`, la partie des programmes Windows que seul
Windows peut compiler, depuis la publication de la même version, et vérifie sa
somme SHA-256. Elle est rangée dans `~/.brique/targets`. Sans Internet, copiez-y
le fichier, ou indiquez-le dans la variable `BRIQUE_WINDOWS_RUNTIME`.

* Les programmes sont pour les processeurs Intel et AMD 64 bits (x86-64).
* Aucun éditeur de liens ni outil Windows n'est nécessaire.
* Une fonction C (`extern fn`) est cherchée quand le programme tourne, sur
  Windows.
* Les autres sens n'existent pas encore : un programme Linux ou macOS se fait
  sur Linux ou macOS.

## Construire brique sans le code natif

Il demande Rust 1.97 ou plus récent. Avec un Rust plus ancien, construisez avec
`--no-default-features` pour le laisser de côté.
