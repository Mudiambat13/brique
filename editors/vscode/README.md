# BRIQUE for VS Code

Colors `.bq` files and shows errors and warnings while you type, with the BRIQUE
language server (`brique lsp`).

[Guide en français](https://github.com/Mudiambat13/brique/blob/main/docs/fr/vscode.md)

## Install

You need VS Code 1.80, Node.js 20, and the `brique` command
(`cargo install --path crates/brique-cli` in the repository). In this folder:

```sh
npm install
npm run package
code --install-extension brique-0.9.0.vsix
```

Without the `code` command: in the Extensions view, open the `...` menu and choose
*Install from VSIX...*.

## If errors are not shown

VS Code must find `brique`. Set `brique.serverPath` to its full path (`which
brique`, or `where brique` on Windows), then reload the window. What the server
says is in *View > Output*, under BRIQUE.

## Status

Highlighting and diagnostics only: no completion, hover or go to definition yet.
The grammar is checked against the lexer by the repository's tests. The extension
itself was tried by hand in code-server (VS Code in a browser) on Linux; it is not
run in CI.

To work on it, open this folder in VS Code and press F5.
