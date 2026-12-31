#!/bin/sh
# The text of a release: how to install it, then its part of the changelog.
set -eu
version=$1
cat <<TEXT
## Install / Installer

Linux, macOS:

\`\`\`sh
curl -fsSL https://github.com/Mudiambat13/brique/releases/latest/download/install.sh | sh
\`\`\`

Windows (PowerShell):

\`\`\`powershell
irm https://github.com/Mudiambat13/brique/releases/latest/download/install.ps1 | iex
\`\`\`

VS Code: \`brique-vscode.vsix\`. Guides: [français](https://github.com/Mudiambat13/brique/blob/v$version/docs/fr/installation.md) · [English](https://github.com/Mudiambat13/brique/blob/v$version/README.md#getting-started)

## Changes

TEXT
part=$(awk -v start="## [$version]" '
    index($0, "## [") == 1 { on = index($0, start) == 1; next }
    on' CHANGELOG.md)
if [ -z "$part" ]; then
    echo "CHANGELOG.md has no part for $version" >&2
    exit 1
fi
printf '%s\n' "$part"
