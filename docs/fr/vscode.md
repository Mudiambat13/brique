# L'extension VS Code

[Documentation en français](README.md) · [English](../../editors/vscode/README.md)

![Un programme BRIQUE dans VS Code, avec une erreur soulignée](../images/vscode.png)

Elle apporte :

* la coloration des fichiers `.bq` ;
* les erreurs et les avertissements pendant que vous écrivez ;
* la complétion : variables, fonctions, champs et méthodes, avec leur type ;
* le type et la documentation `///` au survol ;
* « aller à la définition », y compris dans un autre fichier ;
* le plan du fichier, et la mise en forme ;
* la fermeture automatique des parenthèses, accolades et guillemets ;
* l'icône des fichiers BRIQUE.

![La liste des champs et des méthodes proposés après un point](../images/vscode-completion.png)

| Pour | Faites |
|---|---|
| compléter | tapez `.`, `::` ou le début d'un nom, ou `Ctrl+Espace` |
| voir un type | passez la souris sur un nom |
| aller à la définition | `F12`, ou `Ctrl` + clic |
| mettre en forme | `Maj+Alt+F` |
| trouver une fonction du fichier | `Ctrl+Maj+O` |

Elle ne sait pas encore renommer, ni trouver tous les usages d'un nom. Elle n'est
pas dans la boutique de VS Code : on la construit à
partir du dépôt, en trois commandes.

## Ce qu'il faut

* **VS Code** 1.80 ou plus récent ;
* **Node.js** 20 ou plus récent, avec `npm` ([nodejs.org](https://nodejs.org)) ;
* **la commande `brique`**, qui trouve les erreurs : voir
  [Installer BRIQUE](installation.md).

Vérifiez dans un terminal :

```sh
brique --version
node --version
```

## 1. Construire l'extension

Dans le dossier du dépôt `brique` :

```sh
cd editors/vscode
npm install
npm run package
```

Vous obtenez le fichier `brique-0.9.0.vsix`.

## 2. L'installer

Avec le terminal :

```sh
code --install-extension brique-0.9.0.vsix
```

Ou avec la souris :

1. ouvrez VS Code et la vue **Extensions** (`Ctrl+Maj+X`, sur Mac `Cmd+Maj+X`) ;
2. cliquez sur **`···`** en haut de cette vue ;
3. choisissez **Installer à partir de VSIX…** ;
4. sélectionnez `brique-0.9.0.vsix`.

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
| `npm: command not found` | Node.js n'est pas installé. |
| Des erreurs qui ne correspondent pas à `brique run` | Deux versions de `brique` coexistent : vérifiez `brique.serverPath`. |

Les messages du serveur sont dans **Affichage → Sortie**, en choisissant
**BRIQUE** dans la liste.

## Mettre à jour, enlever

La complétion, le survol et les définitions viennent de `brique` : si vous aviez
une version plus ancienne, c'est elle qu'il faut réinstaller.

Pour mettre à jour, faites `git pull`, réinstallez `brique`, puis reprenez les
étapes 1 et 2.

```sh
code --uninstall-extension brique.brique
```

## Pour modifier l'extension

Ouvrez le dossier `editors/vscode` dans VS Code et appuyez sur `F5` : une
seconde fenêtre s'ouvre avec votre version.
