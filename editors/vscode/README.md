# BRIQUE for VS Code

For `.bq` files: colors, errors while you type, completion, types and documentation
on hover, go to definition, references, renaming, outline and formatting. All but the colors come from the
BRIQUE language server (`brique lsp`).

[Guide en français](https://github.com/Mudiambat13/brique/blob/main/docs/fr/vscode.md)

## Install

You need VS Code 1.80 and the
[`brique` command](https://github.com/Mudiambat13/brique#getting-started). Download
[brique-vscode.vsix](https://github.com/Mudiambat13/brique/releases/latest/download/brique-vscode.vsix),
then:

```sh
code --install-extension brique-vscode.vsix
```

Without the `code` command: in the Extensions view, open the `...` menu and choose
*Install from VSIX...*.

## If errors are not shown

VS Code must find `brique`. Set `brique.serverPath` to its full path (`which
brique`, or `where brique` on Windows), then reload the window. What the server
says is in *View > Output*, under BRIQUE.

## Status

No signature help or debugger yet. Renaming (F2) changes the whole project, the
folder with a `brique.toml`. It is refused when the
new name already means something else where the old one is used.
The grammar is checked against the lexer by the repository's tests. The extension
itself was tried by hand in code-server (VS Code in a browser) on Linux; it is not
run in CI.

To work on it, open this folder in VS Code, run `npm install` and press F5.
`npm run package` makes the `.vsix`.
