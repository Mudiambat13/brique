<p align="center">
  <img src="../assets/stone-banner.svg" alt="Stone, the BRIQUE package manager" width="100%">
</p>

# Stone, the package manager

[Français](fr/stone.md)

## The manifest: `brique.toml`

```toml
[package]
name = "my-app"
version = "0.1.0"
edition = "2027"

[dependencies]
geometry = { path = "../geometry", version = "^1.2" }
colors = { git = "https://example.org/colors.git", tag = "v1.0.0" }
```

Each dependency is written on one line. Its name must be the `name` of the
package found there.

| Key | Meaning |
|---|---|
| `path` | a directory, relative to this file, written with `/` |
| `git` | an `https://`, `ssh://` or `file://` address |
| `tag`, `branch`, `rev` | which commit of the repository; one at most (default: its main branch) |
| `version` | a constraint the package's version must satisfy |

Constraints, separated by commas when there are several:

| Written | Accepts |
|---|---|
| `1.2.3` or `^1.2.3` | from 1.2.3 up to 2.0.0, excluded (`^0.2.3`: up to 0.3.0) |
| `~1.2.3` | from 1.2.3 up to 1.3.0, excluded |
| `=1.2.3` | that version |
| `>=1.2, <3` | both bounds |
| `*` | any |

## Commands

| Command | Effect |
|---|---|
| `stone new [--lib] DIR` | create a project |
| `stone add NAME --path DIR` or `--git URL` | add or replace a dependency, install it |
| `stone remove NAME` | remove it |
| `stone install` | fetch what is missing, write `brique.lock` |
| `stone update [NAME]` | the same, but with the newest commits |

`add` and `remove` change nothing if the result cannot be resolved. `run`,
`check`, `test` and `compile` never download or write packages: they ask for
`stone install` when something is missing.

`brique add`, `remove`, `install`, `update`, `new` and `init` do the same as the
`stone` commands. The programs are run by `brique` (`brique run`).

## A library

Its `src/lib.bq` is what `import geometry;` gives; `import geometry::shapes;`
gives `src/shapes.bq`. Only `pub` items can be used. An application can have a
`lib.bq` next to its `main.bq` too.

## Resolution

* A package appears **once** in a program. Two packages that want it from
  different places, or a version constraint that does not hold, are an error:
  nothing is chosen silently.
* Packages cannot depend on each other in a circle.
* The dependencies of a package that comes from git must come from git.
* At most 256 packages per program.

## The lockfile: `brique.lock`

Commit it. For each package it records the version, the place, and for git the
exact commit and a SHA-256 checksum of all its files. The same manifests and
lockfile give the same sources on every machine.

* Downloaded packages are in `.brique/packages` (not to be committed). Their
  checksum is verified **every time** the project is compiled: a changed file
  is refused, and `stone install` restores it.
* A package downloaded again has to match the checksum too.
* Local packages (`path`) have no checksum: they are meant to be edited.

## Safety

* Installing a package runs none of its code. There are no build scripts.
* Once compiled in, its code has the rights of the program: `--allow-fs` and
  `--allow-ffi` apply to all packages. Read what you depend on.
* The checksum shows that a package is the one that was locked, not that its
  author can be trusted.
* `git` must be installed. It uses your credentials but never asks for any.

## Not available

A registry, publishing, several versions of one package in a program,
development-only dependencies, and packages in a subdirectory of a repository.
