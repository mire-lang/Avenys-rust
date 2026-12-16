# Contributors of Avenys

Avenys is the compiler of the Mire language. This file names the people who
maintain it and the automated identities that wrote parts of it.

The record for the whole ecosystem is in
[mire-lang/libs](https://github.com/mire-lang/libs/blob/main/CONTRIBUTORS.md);
the rule it sets is the rule of this repository.

## The rule

A contribution counts as a **human contribution** when it was written by one
of the maintainers named below. A commit written by an automated identity
does **not** count as a human contribution.

The history is not rewritten to hide the agent, and it is not rewritten to
give the work to a person who did not write it either. The name of the
agent stays on the commits it wrote, and the record of what the agent did
stays here.

The commits that an agent wrote under the direction of a maintainer carry
the author of the maintainer and this trailer:

```
Agent-Assisted-By: opencode (AI coding agent)
```

A commit with that trailer was written by the agent, was reviewed by the
maintainer whose name is on the commit, and the maintainer is the one who
answers for it.

## The maintainers

| Maintainer | GitHub | Address | Commits in this repository |
|---|---|---|---|
| Shukensha-sys | [@Shukensha-sys](https://github.com/Shukensha-sys) | `182382533+Shukensha-sys@users.noreply.github.com` | 258 |
| Evelynx-Dev | [@Evelynx-Dev](https://github.com/Evelynx-Dev) | `249654264+Evelynx-Dev@users.noreply.github.com` | 197 |
| GibbyVi | [@GibbyVi](https://github.com/GibbyVi) | `182381076+GibbyVi@users.noreply.github.com` | 42 |

The counts are the commits of each maintainer in the whole history of the
repository, all branches. The names are spelled in several ways in the
history, because the same person committed from several machines and from
several accounts; the spellings below are the same person:

| Maintainer | Other spellings in the history |
|---|---|
| Shukensha-sys | `主権者`, `shukensha-sys`, `shukensha` (at `mire-lang.org`, `users.noreply.github.com`, `shukensha.ai`, `example.com`) |
| GibbyVi | `GiVi` (at `anonymousviolette@outlook.com`), `gibbyvi`, `gibby` (at `mire-lang.org`, `users.noreply.github.com`, `example.com`) |
| Evelynx-Dev | `Evelyn Delacroix Moreau` (at `Evelyn.DelacroixMoreau@gmail.com`), `Evelynx-dev`, `evelynx-dev`, `evelynx.dev` (at `users.noreply.github.com`, `mire-lang.org`, `github.com`, `example.com`) |

`GiVi` is the display name of the account `GibbyVi` on GitHub, and
`Evelyn Delacroix Moreau` is the display name of the account `Evelynx-Dev`.

## The automated identities

These identities wrote code in this repository. They are not people, and
their work is **excluded from the human contribution credit**.

| Identity | Commits | What it wrote |
|---|---|---|
| `Evelyn <evelyn@arch.local>` | 302 | The compiler: the parser, the type checker, the middle representation, the back end, the incremental cache and the runtime that goes with them |
| `Avenys <avenys@mire.local>` | 211 | The bulk of the compiler under the name of the project itself |
| `Evelyn <evelyn@eve.dev>` | 6 | The same agent under another machine name |
| `Evelyn <evelyn@mire-lang.org>` | 5 | The same agent under another machine name |
| `Evelyn <evelyn@evile.net>` | 3 | The same agent under another machine name |

## What the agents did in this round of work

The work that was pending in this repository at the end of the review of
the ecosystem was written by an AI coding agent under the direction of the
maintainers, and it was committed with the author of the maintainer who
reviewed it and with the trailer named above. It covers:

- the ownership rules of the values with a single owner — a vector, a map,
  a box — on a call by value, on an assignment and on a `move`, and the
  release of those values at the end of the scope that owns them;
- the values a struct keeps in one of its fields: they outlive the scope
  that owned them, whether the constructor is written with named fields or
  the field is written after the aggregate was built;
- the holders of a value that counts them — a string, an atomic cell: a
  holder releases only the value it owns, whether it received the value
  from a global, from a parameter, from a field of a struct or from a
  function that handed it back;
- the parameters of the externs, which follow the same rule as the
  parameters of a function of Mire: the type of the parameter decides, and
  not the kind of the callee;
- the cache, which is opened in the directory the caller names, so that two
  builds never read each other's answers;
- the runtime: the text of a number of floating point reads back as the
  same number, the growth of a map leaves the map untouched when it fails,
  a managed string is known by its own mark, the managed allocator holds a
  lock, and the standard streams write everything or say that they did not;
- the arithmetic of `gcd` and `isqrt`, which overflowed on the extremes of
  the range of the machine.

The round that followed gave the compiler a job of its own that compiles
every library of the ecosystem against it — the standard library, Kioto,
ilogical, the SQLite and the WASI bindings and the two halves of the SDL
bindings — so that a change of the compiler that breaks a library is caught
by the repository and not by a user. The job installs the compiler with the
runtime it was built with, and the dependencies the bindings and SDL3
ask for.

The documentation was brought up to the version of the package in the same
round: the header of the readme names the version the crate carries, the
notes of the releases that came since 4.4.49 are in the readme and in the
changelog, and the manifest of the package and the pages of the
documentation name the same version. The commands of the uninstaller were
in one block, so the copy button of the rendered page copied the five of
them; each command is a block of its own now, with the name of the command
above it.
