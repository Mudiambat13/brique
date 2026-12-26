# BRIQUE for VS Code

Syntax highlighting for `.bq` files and live diagnostics from the BRIQUE
language server (`brique lsp`).

## Use it

1. Install the `brique` command (`cargo install --path crates/brique-cli` from the
   repository) and check that `brique --version` works.
2. In this folder run `npm install` (it installs `vscode-languageclient`).
3. Open this folder in VS Code and press F5 to start an Extension Development
   Host, or package it with `npx @vscode/vsce package` and install the `.vsix`.

If `brique` is not on `PATH`, set `brique.serverPath` in the settings.

## Status

Highlighting and diagnostics only. The server does not provide hover,
go to definition or completion yet. This extension has been checked for valid
JSON and JavaScript syntax and against the lexer's keyword list by the
repository tests, but it has not been run inside VS Code in this repository's
CI.
