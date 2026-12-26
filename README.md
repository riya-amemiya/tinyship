# tinyship

Shell prompt for bash, fish, and zsh that reads the `starship.toml` you already have and prints the same prompt as [starship](https://starship.rs) 1.28.1 for the modules it supports. It is faster because it finds the changes in a Git repository without `git status`, and the versions that goenv, nodenv, and pyenv select without their shims.

## Installation

```bash
cargo install tinyship
```

tinyship is developed and tested on macOS. On Linux, only compilation has been checked. Windows is not supported. The bash setup is tested with bash 3.2, which macOS includes, and bash 5.3.

## Setup

Add the line for your shell, in place of the line that starts starship if you have one.

bash, in `~/.bashrc`:

```bash
eval "$(tinyship init bash)"
```

fish, in `~/.config/fish/config.fish`:

```fish
tinyship init fish | source
```

zsh, in `~/.zshrc`:

```zsh
eval "$(tinyship init zsh)"
```

## Configuration

tinyship reads `~/.config/starship.toml`, or the file that `STARSHIP_CONFIG` names, each time it prints a prompt. The [starship documentation](https://starship.rs/config/) describes the settings.

These modules are not supported and print nothing: `azure`, `claude_context`, `claude_cost`, `claude_model`, `container`, `custom`, `direnv`, `env_var`, `fill`, `fossil_metrics`, `git_metrics`, `hg_state`, `jj_bookmark`, `jj_change`, `jj_metrics`, `jj_status`, `kubernetes`, `localip`, `mise`, `nats`, `netns`, `openstack`, `pixi`, `scaleway`, `shell`, `shlvl`, `singularity`, `spack`, `status`, `sudo`, `time`, `username`, `vcs`, and `vcsh`.

tinyship also differs from starship in these ways:

- The right prompt (`right_format`), the transient prompt, and profiles are not supported.
- `init`, `prompt`, and `time` are the only commands.
- The `battery` module works only on macOS.
- `git_status` shows no changes in a repository that is stored as an ordinary directory inside another repository, because its configuration could run commands.
- No warning is printed for an invalid setting or for a command that times out.

## Speed

Mean time to print one prompt with the same `starship.toml`, from 60 runs of each program in [hyperfine](https://github.com/sharkdp/hyperfine) on an Apple silicon Mac:

| Directory                           | starship 1.28.1 | tinyship |
| ----------------------------------- | --------------- | -------- |
| Go module whose Go comes from goenv | 169.1 ms        | 6.3 ms   |
| Rust workspace                      | 11.4 ms         | 3.4 ms   |
| Small Rust crate                    | 9.9 ms          | 2.2 ms   |
| Directory outside a repository      | 5.1 ms          | 1.7 ms   |

In the first row, `go version` takes about 162 ms through the goenv shim. When goenv, nodenv, or pyenv selects a complete version such as `1.27.0`, tinyship starts the program of that version directly. For any other setting, such as `1.27` or `system`, it starts the shim and is about as fast as starship.

In the first three rows, tinyship reads the changes from the files of the repository. It runs `git status` instead when the repository uses something that it cannot read, such as submodules, filters like the one of Git LFS, or a sparse checkout.

## Development

```bash
cargo test
```

`tests/parity.rs` compares the output with starship 1.28.1 and skips its tests when that version is not on `PATH`. The tests whose names start with `installed_` use your own `starship.toml` and tools, so they fail if your prompt shows a module that tinyship does not support.

## License

[MIT](LICENSE). Parts of tinyship are derived from starship, starship-battery, os_info, and nu-ansi-term, whose ISC and MIT notices are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
