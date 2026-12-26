# Architecture

This document explains how tinyship turns a `starship.toml` into a prompt, where each part of the code is, and which decisions a change has to keep. The [README](../README.md) covers the setup and the differences from starship that a user sees.

## Decisions

- tinyship prints what starship 1.28.1 prints, odd cases included. The version is fixed because the tests run both programs and compare their output.
- The crate has four dependencies, which have the same author as tinyship: haymdall searches for bytes and substrings, matchador matches the patterns of `.gitignore` and `.gitattributes`, ninjson parses JSON, and runicode composes file names. The other parsers, the regular expressions of the modules, and the version comparison are in `src/`, and each covers what the supported modules need instead of a whole format.
- `regex.rs` stays beside matchador. A module uses each of its patterns once, and compiling a pattern takes longer than interpreting it once.
- Nothing is kept between two prompts. Each run reads the configuration, the directory, and the repository again, so the next prompt shows the result of a branch switch or an upgrade.
- The speed comes from starting fewer programs. tinyship reads a file when the answer is in one, finds the changes in a repository without `git status`, starts the real program instead of the shim of a version manager, and runs the remaining commands at the same time.

## From the command line to the prompt

1. `args.rs` parses the command line. The options of `prompt` have the names that starship uses, so the tests can pass the same arguments to both programs.
2. `Context::new` in `context.rs` collects the environment and the configuration file. It reads the directory listing and the repository only when a module first asks for them.
3. `prompt.rs` parses `format` and selects the modules that it names. `$all` stands for every module that neither `format` nor `right_format` names.
4. Each selected module says in `detect` whether it has something to show. If it has, `render` returns segments, which are pieces of text with a style.
5. `format.rs` puts the segments in their places, `paint.rs` writes them with escape codes, and `escape.rs` encloses the escape codes in the marks that bash and zsh need to compute the width of the line.

`TERM=dumb` gives a fixed prompt, and a `format` that cannot be parsed gives `>`.

## Source files

| Files in `src/`                                                                                     | Purpose                                                              |
| --------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| `main.rs`, `lib.rs`, `args.rs`                                                                      | Command line                                                         |
| `context.rs`, `config.rs`                                                                           | Everything a prompt depends on                                       |
| `prompt.rs`, `format.rs`, `segment.rs`, `style.rs`, `paint.rs`, `escape.rs`                         | Format strings, styles, and escape codes                             |
| `modules/`                                                                                          | The modules of the prompt                                            |
| `exec.rs`, `shims.rs`, `files.rs`, `sys.rs`                                                         | Programs, version managers, files, and system calls                  |
| `git.rs`, `git_config.rs`                                                                           | Git repositories and their configuration                             |
| `git_changes.rs`, `git_staged.rs`, `git_renames.rs`, `git_tracked.rs`, `git_untracked.rs`           | The changes in a repository                                          |
| `git_history.rs`                                                                                    | The distance to the upstream                                         |
| `git_index.rs`, `git_objects.rs`, `inflate.rs`                                                      | The index and the objects of Git                                     |
| `git_ignore.rs`, `git_attributes.rs`, `git_patterns.rs`                                             | `.gitignore` and `.gitattributes`                                    |
| `toml.rs`, `json.rs`, `yaml.rs`, `xml.rs`, `ini.rs`                                                 | Parsers. `json.rs` is only for JSON with comments                    |
| `regex.rs`, `version.rs`, `semver.rs`, `timestamp.rs`, `unicode.rs`, `sha1.rs`                      | Regular expressions, versions, dates, grapheme clusters, and hashes  |
| `memory.rs`, `os_info.rs`, `power.rs`                                                               | Memory, operating system, and battery                                |
| `init.rs`, `init/`                                                                                  | The scripts that `tinyship init` prints                              |
| `testing.rs`                                                                                        | Helpers for the unit tests                                           |

`sys.rs`, `memory.rs`, and `power.rs` contain their own declarations of the system functions that they call, because tinyship does not use the `libc` crate.

Loading IOKit, the macOS framework that describes the battery, would add about 0.6 ms to every prompt. `power.rs` therefore first reads the charge that macOS publishes as the state of the notification `com.apple.system.powersources.percent`. It loads IOKit only if that charge is missing or can be at or below the highest `threshold` of the `battery` module. Apple does not document the layout of the state, so it is taken from the published [source of IOKit](https://github.com/apple-oss-distributions/IOKitUser).

## Modules

`modules/mod.rs` lists the modules in the order of `$all`. A module is a name, a `detect` function, and a `render` function. `detect` returns one of these verdicts:

| Verdict        | Meaning                                                                    |
| -------------- | -------------------------------------------------------------------------- |
| `Hidden`       | The module prints nothing                                                  |
| `Ready`        | `render` usually starts no program                                         |
| `NeedsCommand` | `render` usually starts a program or searches a repository for changes     |

If two or more modules return `NeedsCommand`, each of them is rendered on its own thread and the others on the main thread. The verdict decides nothing else, so a wrong choice between `Ready` and `NeedsCommand` costs time but does not change the output.

Most languages are entries of the `languages!` table in `modules/languages.rs`, with their defaults and a function that finds the version. `modules/language.rs` holds the settings that all language modules share, and `modules/cc.rs` covers `c`, `cpp`, and `fortran`. Every other module has its own file.

To add a module:

1. Add an entry to `languages!` if the module only shows the version of a language. Otherwise create a file in `modules/` with `detect` and `render`.
2. Add the name to `modules!` in `modules/mod.rs`, at its position in the default order of starship.
3. Read every key that starship has for the module. The next section gives the reason.
4. Add unit tests to the file and a comparison to `tests/parity.rs`.
5. Remove the name from the list of unsupported modules in the README.

## Configuration

`config.rs` reads settings through a `Reader`. When one setting of a module has the wrong type, starship ignores the whole table of that module. `Config::module` does the same by calling the read function again without the table. A module therefore has to read every key that starship knows, even one that has no effect in tinyship, such as `use_git_executable` in `git_status`.

A file that is not valid TOML leaves every setting at its default.

## Format strings

A format string can contain text, variables (`$name` or `${name}`), styled groups (`[text](style)`), and conditional groups (`(text)`), which appear only when one of their variables has a value.

A variable is evaluated when the format first uses it, so a format without `$version` does not start the version command. The kind of the value decides what happens to it:

| `Value`    | Contents                                                                     |
| ---------- | ---------------------------------------------------------------------------- |
| `Text`     | Plain text, which is treated as untrusted                                    |
| `Format`   | A format string from the configuration, such as a symbol                     |
| `Segments` | Parts that are already rendered                                              |
| `Invalid`  | The result of a format string that cannot be parsed. It hides the module     |

## Untrusted input

tinyship runs in every directory that the user enters, so it cannot trust file names, file contents, branch names, or the output of programs.

- `Segment::untrusted` shows control characters in caret notation, such as `^[` for the escape character. It keeps only colors, text styles, and links to `http` and `https` addresses, and `paint.rs` ends them after the value.
- `escape_for_shell` escapes `\`, `$`, and the backtick for bash, and `%` for zsh. bash runs `$(...)` in `PS1`, so a branch name could otherwise run a command.
- `read_file` and `read_bytes` read only regular files of up to 100 MiB and do not wait for a named pipe.
- The index, the objects, and the pattern files of a repository can be damaged or huge on purpose. The code that reads them checks every length and position, because a release build ends at the first panic. It also limits the sizes that it accepts and stops when `command_timeout` has passed.

## Programs

`Context::exec` finds a program in `PATH` and asks `shims.rs` whether it is a shim of goenv, nodenv, or pyenv. If the selected version is one complete number, such as `1.27.0`, and nothing customizes the version manager, tinyship starts the program of that version directly. In every other case it starts the shim.

`exec.rs` stops a program that runs longer than `command_timeout`. A program that takes too long, fails, or prints something other than UTF-8 is treated as if it were not installed.

`Context::exec_in_empty_dir` starts a program in an empty temporary directory, so files in the current directory do not affect it. The `elixir` and `erlang` modules use it.

`modules/rust.rs` selects the toolchain by the rules of rustup and reads its version from the manual page `share/man/man1/rustc.1`. It starts `rustc` if that page has no version or if `rustc` does not come from rustup.

## Git

`git.rs` finds the repository and reads the branch, the commit, the upstream, and the state, such as a merge in progress, from the files in the Git directory. The modules start `git` only for these purposes:

- the changes in the work tree and the distance to the upstream (`git_status`), if `git_changes.rs` cannot find them
- the tag of a commit (`git_commit` with `tag_disabled = false`)
- the branch of a repository in the reftable format, which `git.rs` cannot read

The configuration of a repository can name commands that Git runs, and someone else may have written it. `Repo::run` therefore starts every `git` command with these limits:

- `core.fsmonitor` stays on only if it is `true`, which is the monitor in Git itself. Any other value that turns it on is the path of a command.
- `safe.bareRepository` is `explicit`, so Git 2.38 and later refuse a repository that is an ordinary directory inside another repository. `git clone` copies such a directory together with its configuration, and entering it would be enough to run the commands in it. starship shows the changes in such a repository, and tinyship does not.
- Git takes no optional locks, downloads no missing objects, and uses no network protocol.

`git status` finds the repository through `-C`, so Git applies `safe.bareRepository` and checks who owns the repository. The other commands pass `--git-dir`, which skips both checks. `git status` still runs the filters that the configuration of a `.git` directory defines, because Git needs them to compare files.

### Changes without `git status`

`git_changes::read` starts no program. It makes three comparisons at the same time:

- `git_staged.rs` compares `HEAD` with the index. It skips every folder whose object ID is in the cache of the index, and `git_renames.rs` pairs renamed files by the score that Git uses. `git_history.rs` then counts the commits between `HEAD` and the upstream.
- `git_tracked.rs` compares the index with the work tree. It compares the size and the times of each file with those in the index, and the content only if they leave the answer open.
- `git_untracked.rs` lists the folders of the work tree and skips what is in the index or ignored.

The result must be the same as that of `git status`. When tinyship cannot be sure that it is, `git_changes::read` returns `None`, and `git_status` runs `git status`. The main cases are:

- submodules, filters such as the one of Git LFS, and sparse checkouts
- repositories that use SHA-256, reftable, a split index, or replaced objects, and repositories of another user
- a setting or an attribute whose value tinyship does not know, and an environment variable that changes which files Git reads
- more than 2,000 commits to visit between `HEAD` and the upstream
- more than 25,000 files in a repository that uses the monitor and the untracked cache of Git, because Git is faster there

If `command_timeout` passes first, the prompt shows only the distance to the upstream, as it does when `git status` takes too long.

A new shortcut or a newly supported setting needs a test that compares the result with the installed `git`, like those in `modules/git_status.rs`. If the answer can differ in one case, return `None` in that case.

## Shell scripts

`tinyship init` prints a script from `src/init/` that contains the absolute path of the running program. The script passes the exit status, the duration of the last command, and the number of jobs to `tinyship prompt`, and it exports `STARSHIP_SHELL`, which selects the escaping.

`tinyship.bash` measures the duration in one of two ways:

- From bash 5, an expression in `PS0` stores `EPOCHREALTIME` before each command. It starts no process.
- An older bash, such as version 3.2 on macOS, has no `EPOCHREALTIME`. The script uses a `DEBUG` trap and `tinyship time` there, and an existing `DEBUG` trap still runs.

In `PROMPT_COMMAND`, `tinyship_precmd_pre` comes first and `tinyship_precmd_post` last. The first function saves the exit status before another hook can change it, and the last one prints the prompt after the other hooks have run. Both return the saved status, so the hooks between them see it too.

`tinyship.zsh` uses the `precmd` and `preexec` hooks, and a `zle-keymap-select` widget that also calls the widget it replaces. `tinyship.fish` defines `fish_prompt` and takes the duration from `CMD_DURATION`.

## Tests

The unit tests are in the files that they test. `ModuleRenderer` in `testing.rs` renders one module with a given directory, environment, and command output.

`tests/parity.rs` runs starship 1.28.1 and tinyship with the same input and compares the output for bash, fish, zsh, and no shell. `Sandbox` in `tests/common/mod.rs` creates a temporary home directory, a work directory, and a directory for fake programs. `agrees()` compares the two outputs. `shows(text)` also requires the text in the output of starship, so the test cannot pass because both prompts are empty.

- A comparison gets three attempts, because values such as the memory usage change between the two runs.
- The tests whose names start with `installed_` use the `starship.toml` and the tools of the person who runs them. They raise `command_timeout` to 10 seconds, because a shim can take longer than the default of 500 ms while many tests run.
- The bash tests imitate the prompt cycle in `bash -c`. Interactive shells in parallel tests compete for the terminal, which can stop the whole test run.
- The bash tests run both the `bash` on `PATH` and `/bin/bash`, which is version 3.2 on macOS.
