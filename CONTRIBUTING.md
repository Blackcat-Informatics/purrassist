<!-- SPDX-FileCopyrightText: 2026 Blackcat Informatics Inc. -->
<!-- SPDX-License-Identifier: MIT OR Apache-2.0 OR MulanPSL-2.0 -->
# Contributing

## Contributor License Agreement

Contributions are subject to the Blackcat Informatics® Inc.
[Individual Contributor License Agreement v2.0](https://gist.github.com/paudley/9dc0e45e79ad668b4c74b6c55a93e710).

Every pull request into `main` must pass CLA Assistant’s `license/cla` check.
This includes documentation changes and small fixes. If CLA Assistant asks
you to sign, follow the link on the pull request and sign in with GitHub.

Your signature covers contributions to Blackcat-Informatics repositories
whose contribution guides refer to this agreement when you submit your work.

Contributors are responsible for the provenance and licensing of everything they
submit, regardless of the tools, methods or assistance used in its creation.

## Development

Read `.goals`, `AGENTS.md`, and `docs/IMPLEMENTATION.md`. Work in Rust, preserve
unrelated changes, and keep implemented capabilities distinct from plans.

Run `make check` before committing. Never bypass commit hooks. Focused tests do
not replace the full gate. Changes to recovery should test uncertainty, resource
exhaustion, original-source retention, and whole-output validation as well as the
successful correction. Editing changes should test stale inputs and exact undo.

The core has zero third-party Cargo dependencies and no ambient I/O. Any external
dependency, generated dataset, test tool, or vendored source needs a recorded
purpose, exact identity, license, and provenance. Do not add a dependency merely
to simplify a small algorithm. Keep all source attribution intact.

Use meaningful Rustdoc examples and error semantics. Keep formatting and lint
warnings clean. Capability or performance claims need executable evidence;
`docs/QUALIFICATION.md` records the executable evidence and its limits, including its
Known limitations section.

First-party contributions use MIT OR Apache-2.0 OR MulanPSL-2.0. Every new file needs
an SPDX header (`SPDX-FileCopyrightText` and `SPDX-License-Identifier`) wherever its
format allows comments. Files that cannot carry one, such as JSON, lockfiles and
generated or vendored data, get an annotation in `REUSE.toml` instead. `make reuse`
checks this with REUSE 3.3. Do not include credentials, personal service endpoints, or
private infrastructure in examples, fixtures, metadata, or documentation.
