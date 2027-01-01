# BRIQUE for VS Code

For `.bq` files: colors, errors while you type, completion, types and documentation
on hover, go to definition, references, renaming, outline, formatting, and a debugger. All but the colors come from
the `brique` command (`brique lsp` and `brique debug`).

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

## Debug

Click left of a line number to set a breakpoint, then press F5: the program stops before
this line and shows its variables. F10 goes to the next line, F11 into a function and
Shift+F11 out of it. A run-time error stops the program where it happens. When the program
waits for a line (`read_line`), write it at the bottom of the debug console.

For a condition, right-click left of a line number, choose *Add Conditional Breakpoint*
and write it, such as `price > 1000`. Conditions and the debug console take variables,
operators, `len` and `contains`, not your functions.

In a project, F5 runs the project's program. Arguments and permissions go in
`.vscode/launch.json`:

```json
{
  "version": "0.2.0",
  "configurations": [
    {
      "type": "brique",
      "request": "launch",
      "name": "BRIQUE",
      "program": "${workspaceFolder}",
      "args": ["list"],
      "allow": ["fs"]
    }
  ]
}
```

`allow` takes `fs`, `env`, `run`, `net` and `ffi`, like the `--allow-` options of
`brique run`. `"program": "${file}"` runs the open file, and `"stopOnEntry": true` stops
at the first line. Changing a value is not possible yet, and
executables made by `brique build` cannot be debugged.

## If errors are not shown

VS Code must find `brique`. Set `brique.serverPath` to its full path (`which
brique`, or `where brique` on Windows), then reload the window. What the server
says is in *View > Output*, under BRIQUE.

## Status

No signature help yet. Renaming (F2) changes the whole project, the
folder with a `brique.toml`. It is refused when the
new name already means something else where the old one is used.
The grammar is checked against the lexer by the repository's tests. The extension
itself was tried by hand in code-server (VS Code in a browser) on Linux; it is not
run in CI.

To work on it, open this folder in VS Code, run `npm install` and press F5.
`npm run package` makes the `.vsix`.
