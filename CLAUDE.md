# CLAUDE.md

tinyship is a shell prompt for bash, fish, and zsh. It reads `starship.toml` and prints the same prompt as starship 1.28.1. [docs/architecture.md](docs/architecture.md) explains how the code works and why it is built this way. Read it before you change `src/` or `tests/`.

## Rules

- Match starship 1.28.1 exactly for every supported module, odd cases included. The README lists the intended differences. Run starship or read its source at tag `v1.28.1` before you decide what tinyship should print.
- Start `git` only through `Repo::run` and the methods that call it. They limit the commands that the configuration of someone else's repository can run.
- Depend only on haymdall, matchador, ninjson, and runicode, each pinned to an exact version that Dependabot updates. Write everything else that a module needs in `src/`.
- Do not keep anything between two prompts. There is no cache.
- Do not write comments. The code has none.
- Cover a change in `src/` with a unit test in the same file, and a change in the output with a comparison in `tests/parity.rs`.
- Update `README.md` when the supported modules or the differences from starship change, and `docs/architecture.md` when a statement in it stops being true.
- Pin every GitHub Action to a commit, with its version in a comment on the same line. Dependabot updates both.
- Change `main` only through a pull request.

## Commands

```bash
cargo test --lib
cargo test --test parity
cargo clippy --all-targets
cargo fmt --check
```

The parity tests need starship 1.28.1 on `PATH`, or its path in `TINYSHIP_PARITY_STARSHIP`. Without it they pass without comparing anything.

## Releases

GitHub Actions publishes tinyship to crates.io. Never run `cargo publish` on your own machine.

1. Raise `version` in `Cargo.toml` and run `cargo check`, which updates `Cargo.lock`. The workflow publishes with `--locked` and fails if the two files disagree.
2. Merge the change into `main`.
3. Write the notes in a draft GitHub release. Its tag is the version without a `v`, such as `0.2.0`.
4. Publish the release. This creates the tag, and the tag starts `.github/workflows/release.yml`.

`gh workflow run release.yml` rehearses the publication without an upload. crates.io trusts this repository, the file name `release.yml`, and the `release` environment, so a change to one of them also needs a change to the trusted publisher on crates.io.
