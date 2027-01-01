#!/usr/bin/env python3
"""Writes the licenses of everything that is compiled into `brique`, and so into
the executables it makes, which they ask to be given along."""

import json
import pathlib
import subprocess

data = json.loads(
    subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        check=True,
        capture_output=True,
        encoding="utf-8",
    ).stdout
)
packages = {p["id"]: p for p in data["packages"]}
nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
todo = [i for i in data["workspace_members"] if packages[i]["name"] == "brique-cli"]
found = set()
while todo:
    i = todo.pop()
    if i in found:
        continue
    found.add(i)
    for d in nodes[i]["deps"]:
        # neither the tests nor what only builds
        if any(k["kind"] is None for k in d["dep_kinds"]):
            todo.append(d["pkg"])

out = ["BRIQUE contains these libraries, under these licenses.\n"]
texts = {}
for p in sorted((packages[i] for i in found), key=lambda p: (p["name"], p["version"])):
    if p["source"] is None:
        continue
    out.append(f"* {p['name']} {p['version']}: {p['license']}, {p['repository'] or ''}")
    folder = pathlib.Path(p["manifest_path"]).parent
    for f in sorted(folder.iterdir()):
        if f.is_file() and f.name.upper().startswith(("LICENSE", "COPYING", "NOTICE", "COPYRIGHT")):
            text = f.read_text(encoding="utf-8", errors="replace").strip()
            texts.setdefault(text, []).append(f"{p['name']} {p['version']}, {f.name}")
for text, names in texts.items():
    out.append("\n" + "=" * 78 + "\n" + "\n".join(names) + "\n" + "=" * 78 + "\n\n" + text)
pathlib.Path("THIRD-PARTY.txt").write_text("\n".join(out) + "\n", encoding="utf-8")
print(len(found), "packages,", len(texts), "texts")
