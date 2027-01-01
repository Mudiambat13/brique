// BRIQUE in VS Code: starts `brique lsp` while writing, and `brique debug` to debug.
const fs = require("fs");
const path = require("path");
const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

function executable() {
  return vscode.workspace.getConfiguration("brique").get("serverPath") || "brique";
}

// The project whose sources contain this file, or the file itself.
function programOf(file) {
  for (let dir = path.dirname(file); ; dir = path.dirname(dir)) {
    if (fs.existsSync(path.join(dir, "brique.toml"))) {
      const inside = path.relative(dir, file).split(path.sep)[0];
      return inside === "src" ? dir : file;
    }
    if (dir === path.dirname(dir)) {
      return file;
    }
  }
}

const debugConfigurations = {
  // F5 without a launch.json
  resolveDebugConfiguration(folder, config) {
    if (config.type || config.request || config.name) {
      return config;
    }
    const editor = vscode.window.activeTextEditor;
    if (!editor || editor.document.languageId !== "brique") {
      vscode.window.showInformationMessage("Open a .bq file, then start again.");
      return undefined;
    }
    return { type: "brique", request: "launch", name: "BRIQUE", program: programOf(editor.document.uri.fsPath) };
  },
  resolveDebugConfigurationWithSubstitutedVariables(folder, config) {
    if (!config.cwd && config.program) {
      // the folder of the project, where `brique run` is used
      const isFolder = fs.existsSync(config.program) && fs.statSync(config.program).isDirectory();
      config.cwd = isFolder ? config.program : folder ? folder.uri.fsPath : path.dirname(config.program);
    }
    return config;
  },
};

const debugAdapter = {
  createDebugAdapterDescriptor() {
    return new vscode.DebugAdapterExecutable(executable(), ["debug"]);
  },
};

async function activate(context) {
  context.subscriptions.push(
    vscode.debug.registerDebugConfigurationProvider("brique", debugConfigurations),
    vscode.debug.registerDebugAdapterDescriptorFactory("brique", debugAdapter)
  );
  const command = executable();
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
