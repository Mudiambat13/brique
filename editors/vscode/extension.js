// BRIQUE language client: starts `brique lsp` and connects VS Code to it.
const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

async function activate() {
  const command = vscode.workspace.getConfiguration("brique").get("serverPath") || "brique";
  const serverOptions = { command, args: ["lsp"] };
  const clientOptions = {
    documentSelector: [
      { scheme: "file", language: "brique" },
      { scheme: "untitled", language: "brique" },
    ],
  };
  client = new LanguageClient("brique", "BRIQUE", serverOptions, clientOptions);
  try {
    await client.start();
  } catch (e) {
    client = undefined;
    const settings = "Open settings";
    const choice = await vscode.window.showErrorMessage(
      `BRIQUE: cannot start \`${command} lsp\`, so errors are not shown. Install brique, or set brique.serverPath, then reload the window.`,
      settings
    );
    if (choice === settings) {
      vscode.commands.executeCommand("workbench.action.openSettings", "brique.serverPath");
    }
  }
}

function deactivate() {
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
