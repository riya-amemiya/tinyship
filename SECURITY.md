# Security policy

## Supported versions

Only the latest release on [crates.io](https://crates.io/crates/tinyship) gets security fixes.

## Reporting a vulnerability

Report it privately through [GitHub's vulnerability report form](https://github.com/riya-amemiya/tinyship/security/advisories/new) instead of a public issue or pull request. Include the tinyship version, the operating system, the shell and its version, and the steps that reproduce the problem.

tinyship runs in every directory that you enter, including directories that other people made. It must not run a command that such a directory contains, or pass control sequences from it to your terminal, except for colors, text styles, and links.

Two exceptions are known:

- The configuration in a `.git` directory can define filters, and `git status` runs them. Git's [warning about `.git` directories from untrusted sources](https://git-scm.com/docs/git#_security) therefore applies to tinyship as well. Before Git 2.38, filters also run in a repository that is an ordinary directory inside a cloned repository.
- The `ocaml` module starts esy in a project that uses it, and esy can run commands that the project defines.
