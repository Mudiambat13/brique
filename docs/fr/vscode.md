# L'extension VS Code

[Documentation en français](README.md) · [English](../../editors/vscode/README.md)

![Un programme BRIQUE dans VS Code, avec une erreur soulignée](../images/vscode.png)

Elle apporte :

* la coloration des fichiers `.bq` ;
* les erreurs et les avertissements pendant que vous écrivez ;
* la complétion : variables, fonctions, champs et méthodes, avec leur type ;
* le type et la documentation `///` au survol ;
* « aller à la définition », y compris dans un autre fichier ;
* toutes les utilisations d'un nom, et le renommage dans tout le projet ;
* le plan du fichier, et la mise en forme ;
* le débogueur : arrêter un programme sur une ligne et voir ses variables ;
* la fermeture automatique des parenthèses, accolades et guillemets ;
* l'icône des fichiers BRIQUE.

![La liste des champs et des méthodes proposés après un point](../images/vscode-completion.png)

| Pour | Faites |
|---|---|
| compléter | tapez `.`, `::` ou le début d'un nom, ou `Ctrl+Espace` |
| voir un type | passez la souris sur un nom |
| aller à la définition | `F12`, ou `Ctrl` + clic |
| voir toutes les utilisations | `Maj+F12` |
| renommer partout | `F2` |
| mettre en forme | `Maj+Alt+F` |
| trouver une fonction du fichier | `Ctrl+Maj+O` |
| déboguer | `F9` sur une ligne, puis `F5` |

Renommer change tous les fichiers du projet (le dossier qui contient `brique.toml`),
même ceux qui ne sont pas ouverts. BRIQUE essaie le nouveau nom avant de le proposer, et refuse s'il a déjà un
autre sens à l'un de ces endroits, ou si le programme contient des erreurs qui
pourraient cacher une utilisation. Sans `brique.toml`, seuls les fichiers du même
dossier sont changés.

L'extension n'est pas dans la boutique de VS Code : on l'installe à partir d'un
fichier.

## Ce qu'il faut

* **VS Code** 1.80 ou plus récent ;
* **la commande `brique`**, qui trouve les erreurs : voir
  [Installer BRIQUE](installation.md).

Vérifiez dans un terminal :

```sh
brique --version
```

## 1. La télécharger

[brique-vscode.vsix](https://github.com/Mudiambat13/brique/releases/latest/download/brique-vscode.vsix)

## 2. L'installer

Avec le terminal, dans le dossier du téléchargement :

```sh
code --install-extension brique-vscode.vsix
```

Ou avec la souris :

1. ouvrez VS Code et la vue **Extensions** (`Ctrl+Maj+X`, sur Mac `Cmd+Maj+X`) ;
2. cliquez sur **`···`** en haut de cette vue ;
3. choisissez **Installer à partir de VSIX…** ;
4. sélectionnez `brique-vscode.vsix`.

## 3. Vérifier

1. Créez un fichier `essai.bq` :

   ```bq
   let age: Int = "vingt";
   print(age);
   ```

2. VS Code affiche **BRIQUE** en bas à droite, et souligne `"vingt"` en rouge.
3. `Ctrl+Maj+M` ouvre la liste des problèmes, avec le message
   ``mismatched types: expected `Int`, found `String` ``.
4. Remplacez `"vingt"` par `20` : le soulignement disparaît.

Pour exécuter le fichier, ouvrez le terminal de VS Code et tapez
`brique run essai.bq`.

## Déboguer

Déboguer, c'est arrêter un programme pendant qu'il travaille et regarder ce qu'il
contient. Il faut BRIQUE 0.15.0 ou plus récent.

![Un programme arrêté sur une ligne, avec ses variables à gauche](../images/vscode-debug.png)

1. Ouvrez un fichier `.bq` et cliquez à gauche d'un numéro de ligne : un point rouge
   apparaît. C'est un **point d'arrêt**.
2. Appuyez sur `F5`. Le programme s'arrête juste avant cette ligne.
3. À gauche, **Variables** montre les valeurs, et **Pile des appels** quelles
   fonctions ont mené jusqu'ici.

| Touche | Effet |
|---|---|
| `F5` | continuer jusqu'au prochain point d'arrêt |
| `F10` | passer à la ligne suivante |
| `F11` | entrer dans la fonction appelée |
| `Maj+F11` | sortir de la fonction |
| `Maj+F5` | arrêter le programme |

* Passez la souris sur une variable pour voir sa valeur. En bas, la **console de
  débogage** calcule aussi : `article.nom`, `prix * 3`, `len(liste) > 2`.
* Pour ne s'arrêter que dans un cas, faites un clic droit à gauche du numéro de ligne,
  puis **Ajouter un point d'arrêt conditionnel**, et écrivez par exemple `prix > 1000`.
* Une erreur à l'exécution arrête le programme sur sa ligne, avec ses variables.
* Quand le programme attend une ligne (`read_line`), écrivez-la en bas de la console
  de débogage.
* `Ctrl+F5` lance le programme sans s'arrêter.

Dans un projet, `F5` lance le programme du projet. Pour lui donner des arguments ou
des permissions, créez le fichier `.vscode/launch.json` :

```json
{
  "version": "0.2.0",
  "configurations": [
    {
      "type": "brique",
      "request": "launch",
      "name": "BRIQUE",
      "program": "${workspaceFolder}",
      "args": ["liste"],
      "allow": ["fs"]
    }
  ]
}
```

`allow` accepte `fs` (fichiers), `env`, `run`, `net` (réseau) et `ffi`, comme les
options `--allow-` de `brique run`. `"stopOnEntry": true` arrête à la première ligne,
et `"program": "${file}"` lance le fichier ouvert.

Les conditions et la console acceptent les variables, les opérateurs, `len` et
`contains`, mais pas vos fonctions. Une condition impossible à calculer arrête le
programme, et la console dit pourquoi.

On ne peut pas encore changer une valeur pendant l'arrêt. Le débogueur utilise la machine virtuelle : il ne sert pas
pour un exécutable de `brique build`.

## Réglages

| Réglage | Rôle | Par défaut |
|---|---|---|
| `brique.serverPath` | où se trouve la commande `brique` | `brique`, cherchée dans le `PATH` |

Exemple dans `settings.json` :

```json
{
  "brique.serverPath": "/home/moi/.cargo/bin/brique"
}
```

Sous Windows, doublez les barres :
`"C:\\Users\\moi\\.cargo\\bin\\brique.exe"`.

## En cas de problème

| Ce que vous voyez | Solution |
|---|---|
| Des couleurs, mais jamais d'erreur ; message `cannot start brique lsp` | VS Code ne trouve pas `brique`. Fermez-le complètement et rouvrez-le ; sinon, donnez le chemin complet dans `brique.serverPath`. `which brique` (Windows : `where brique`) l'indique. |
| Aucune couleur | Le fichier doit finir par `.bq`. Sinon, cliquez sur le nom du langage en bas à droite et choisissez **BRIQUE**. |
| `code: command not found` | Dans VS Code, `Ctrl+Maj+P`, puis *Shell Command: Install 'code' command in PATH* (macOS). Ou installez avec la souris. |
| Des erreurs qui ne correspondent pas à `brique run` | Deux versions de `brique` coexistent : vérifiez `brique.serverPath`. |

Les messages du serveur sont dans **Affichage → Sortie**, en choisissant
**BRIQUE** dans la liste.

## Mettre à jour, enlever

La complétion, le survol et les définitions viennent de `brique` : si vous aviez
une version plus ancienne, c'est elle qu'il faut réinstaller.

Pour mettre à jour l'extension, téléchargez le nouveau fichier et installez-le de la
même façon. Pour l'enlever :

```sh
code --uninstall-extension brique.brique
```

## Pour modifier l'extension

Il faut [Node.js](https://nodejs.org) 20 ou plus récent. Dans le dossier
`editors/vscode` du dépôt, lancez `npm install`, ouvrez ce dossier dans VS Code et
appuyez sur `F5` : une seconde fenêtre s'ouvre avec votre version.
`npm run package` construit le fichier `.vsix`.
