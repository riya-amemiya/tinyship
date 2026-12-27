mod common;

use std::env;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use common::Sandbox;
use tinyship::sha1::hex_digest;

fn language(file: &str, program: &str, output: &str, expected: &str) {
    let sandbox = Sandbox::new();
    sandbox.write(file, "");
    sandbox.run().agrees();
    sandbox.program(program, output, "");
    sandbox.run().shows(expected);
}

macro_rules! languages {
    ($($name:ident($file:expr, $program:expr, $output:expr, $expected:expr);)*) => {
        const LANGUAGES: &[(&str, &str, &str)] = &[$(($file, $program, $output)),*];

        $(#[test]
        fn $name() {
            language($file, $program, $output, $expected);
        })*
    };
}

languages! {
    bun("bun.lock", "bun", "1.1.4\n", "v1.1.4");
    c("a.c", "cc", "Apple clang version 13.0.0 (clang-1300)", "v13.0.0-clang");
    c_gcc("a.h", "cc", "cc (Debian) 10.2.1 20210110\nFree Software Foundation", "v10.2.1-gcc");
    cmake("CMakeLists.txt", "cmake", "cmake version 3.17.3\n\nx", "v3.17.3");
    cobol("a.cbl", "cobc", "cobc (GnuCOBOL) 3.1.2.0\n", "v3.1.2.0");
    dart("a.dart", "dart", "Dart SDK version: 2.15.1 (stable)", "v2.15.1");
    deno("mod.ts", "deno", "deno 1.8.3\n", "v1.8.3");
    elixir("mix.exs", "elixir", "1.10\n", "v1.10");
    elixir_full("mix.exs", "elixir", "Erlang/OTP 22 [x]\n\nElixir 1.10 (compiled)\n", "v1.10");
    elm("elm.json", "elm", "0.19.1\n", "v0.19.1");
    erlang("rebar.config", "erl", "22.1.3\n", "v22.1.3");
    fennel("a.fnl", "fennel", "Fennel 1.2.1 on PUC Lua 5.4\n", "v1.2.1");
    fortran("a.f90", "gfortran", "GNU Fortran (x) 14.1.0\n", "14.1.0-gfortran");
    gleam("gleam.toml", "gleam", "gleam 1.0.0\n", "v1.0.0");
    golang("a.go", "go", "go version go1.12.1 linux/amd64\n", "v1.12.1");
    golang_release_candidate("a.go", "go", "go version go1.22rc1 linux/amd64\n", "1.22rc1");
    haskell("a.hs", "ghc", "9.2.1\n", "9.2.1");
    haxe("a.hx", "haxe", "4.3.0-rc.1+\n", "4.3.0-rc.1+");
    helm("Chart.yaml", "helm", "v3.1.1+gafe7058\n", "v3.1.1");
    java("a.java", "java", "openjdk version \"11.0.4\" 2019-07-16\nx", "v11.0.4");
    java_eight("a.java", "java", "java version \"1.8.0_321\"\nx", "1.8.0_321");
    julia("a.jl", "julia", "julia version 1.4.0\n", "v1.4.0");
    kotlin("a.kt", "kotlin", "Kotlin version 1.4.21-release-411 (JRE 14)\n", "v1.4.21");
    lua("a.lua", "lua", "Lua 5.4.0  Copyright\n", "v5.4.0");
    mojo("a.mojo", "mojo", "mojo 24.4.0 (2cb57382)\n", "24.4.0");
    nim("a.nim", "nim", "Nim Compiler Version 1.2.0 [Linux: amd64]\nx", "v1.2.0");
    nodejs("package.json", "node", "v12.0.0\n", "v12.0.0");
    nodejs_nightly("a.js", "node", "v23.0.0-nightly20240501\n", "v23.0.0-nightly20240501");
    ocaml("a.ml", "ocaml", "4.10.0\n", "v4.10.0");
    ocaml_switch("a.ml", "opam", "/x/my-project\n", "(*my-project)");
    odin("a.odin", "odin", "odin version dev-2024-03:fc587c507\n", "dev-2024-03");
    opa("a.rego", "opa", "Version: 0.44.0\nBuild: x", "v0.44.0");
    perl("a.pl", "perl", "5.26.1", "v5.26.1");
    php("a.php", "php", "7.3.8", "v7.3.8");
    purescript("a.purs", "purs", "0.13.5\n", "v0.13.5");
    python("a.py", "python3", "Python 3.8.0\n", "v3.8.0");
    python_beta("a.py", "python3", "Python 3.13.0b1+\n", "3.13.0b1+");
    quarto("a.qmd", "quarto", "1.4.549\n", "v1.4.549");
    raku("a.raku", "raku", "x\nImplementing the Raku programming language v6.d.\nBuilt on MoarVM version 2021.12.\n", "v6.d-moar");
    rlang("a.R", "R", "R version 4.1.0 (2021-05-18)\nx", "v4.1.0");
    red("a.red", "red", "0.6.4\n", "v0.6.4");
    ruby("a.rb", "ruby", "ruby 2.5.1p57 (2018-03-29 revision 63029) [x86_64-linux-gnu]\n", "v2.5.1");
    rust("Cargo.toml", "rustc", "rustc 1.80.0\nrelease: 1.80.0-nightly\nhost: x\n", "v1.80.0-nightly");
    scala("a.scala", "scala-cli", "3.4.1\n", "v3.4.1");
    solidity("a.sol", "solc", "solc, the solidity compiler commandline interface\nVersion: 0.8.16+commit.07a7930e", "v0.8.16");
    swift("Package.swift", "swift-frontend", "Apple Swift version 5.2.2 (x)\n", "v5.2.2");
    typst("a.typ", "typst", "typst 0.10 (360cc9b9)\n", "v0.10");
    vlang("a.v", "v", "V 0.2 30c0659", "v0.2");
    vagrant("Vagrantfile", "vagrant", "Vagrant 2.2.10\n", "v2.2.10");
    xmake("xmake.lua", "xmake", "xmake v3.0.0+HEAD.0db4fe6, x\n", "v3.0.0");
    zig("a.zig", "zig", "0.6.0\n", "v0.6.0");
    buf("buf.yaml", "buf", "1.0.0\n", "v1.0.0");
    crystal("shard.yml", "crystal", "Crystal 0.35.1 (2020-06-19)\n", "v0.35.1");
}

#[test]
fn versions_with_unusual_parts() {
    for version in [
        "1",
        "1.02",
        "1.2.3.4",
        "2024.01.05",
        "1.0.0-0a",
        "1:2.3",
        "1.2_3",
        "1a2b",
        "01.2",
        "1..2",
        "1.2.3-beta.1+x",
        "v1.2",
        "1.2.3+",
        "1-2-3",
        "abc",
        "1.2.3a",
        "a.b.c",
        "1.10.0rc1-2",
        "1.2~3",
        "1.2 3",
    ] {
        let sandbox = Sandbox::new();
        sandbox.write("a.zig", "");
        sandbox.program("zig", version, "");
        for format in [
            "v${raw}",
            "v${major}",
            "${major}.${minor}",
            "${major}|${minor}|${patch}",
        ] {
            sandbox
                .run()
                .config(&format!("[zig]\nversion_format = \"{format}\""))
                .agrees();
        }
    }
}

#[test]
fn versions_on_standard_error() {
    let sandbox = Sandbox::new();
    sandbox.write("a.java", "");
    sandbox.write("a.dart", "");
    sandbox.program("java", "", "openjdk version \"17\"\n");
    sandbox.program("dart", "", "Dart VM version: 2.8.4 (stable)\n");
    sandbox.run().shows("v17");
    sandbox.run().shows("v2.8.4");
}

#[test]
fn versions_without_commands() {
    for (files, expected) in [
        (&[("daml.yaml", "sdk-version: 2.2.0\n")][..], "v2.2.0"),
        (&[("stack.yaml", "resolver: lts-18.12\n")], "lts-18.12"),
        (
            &[("stack.yaml", "resolver:\n  url: x\n")],
            "<custom snapshot>",
        ),
        (
            &[(
                "gradle/wrapper/gradle-wrapper.properties",
                "distributionUrl=https\\://x/gradle-7.5.1-bin.zip\n",
            )],
            "v7.5.1",
        ),
        (
            &[(
                ".mvn/wrapper/maven-wrapper.properties",
                "distributionUrl=https://x/apache-maven-3.9.12-bin.zip\n",
            )],
            "v3.9.12",
        ),
        (&[(".terraform/environment", "development")], "development"),
        (&[("a.tf", "")], "default"),
        (&[("Pulumi.yaml", "name: x\n")], "via"),
    ] {
        let sandbox = Sandbox::new();
        for (file, content) in files {
            sandbox.write(file, content);
        }
        sandbox.run().shows(expected);
    }
}

#[test]
fn dotnet_versions() {
    let sandbox = Sandbox::new();
    sandbox.program("dotnet", "2.1.301 [/sdk]\n3.1.201 [/sdk]\n", "");
    sandbox.write(
        "a/a.csproj",
        "<Project Sdk=\"x\">\n <PropertyGroup>\n  <TargetFramework>net8.0</TargetFramework>\n </PropertyGroup>\n</Project>",
    );
    sandbox.run().directory("a").shows("net8.0");
    sandbox.write("global.json", "{\"sdk\": {\"version\": \"1.2.3\"}}");
    sandbox.run().directory("a").shows("v1.2.3");
    sandbox.run().shows("v1.2.3");
}

#[test]
fn required_versions_change_the_style() {
    let sandbox = Sandbox::new();
    sandbox.program("node", "v12.0.0\n", "");
    sandbox.program("go", "go version go1.12.1 x\n", "");
    for (engines, module) in [
        (">=12", "go 1.10"),
        ("<12", "go 1.16"),
        ("^11 || ^12", "go 1.12.1"),
        ("latest", "go 1"),
        ("12.x", "go 1.13.0"),
        (">=11 <13", "go 2.0"),
        ("~12.0", "module x"),
    ] {
        sandbox.write(
            "package.json",
            &format!("{{\"engines\": {{\"node\": \"{engines}\"}}}}"),
        );
        sandbox.write("go.mod", module);
        sandbox.run().agrees();
        sandbox
            .run()
            .config("[nodejs]\nformat = \"[$version $engines_version]($style)\"\n[golang]\nformat = \"[$version $mod_version]($style)\"")
            .agrees();
    }
}

#[test]
fn python_environments() {
    let sandbox = Sandbox::new();
    sandbox.program("python3", "Python 3.8.0\n", "");
    sandbox.mkdir("project/.venv");
    let environment = sandbox.path("project/.venv");
    let run = || sandbox.run().env("VIRTUAL_ENV", &environment);
    run().shows("(.venv)");
    run()
        .config("[python]\ngeneric_venv_names = [\".venv\"]")
        .shows("(project)");
    for prompt in ["foo", "'foo bar'", "\"(foo)\"", "(foo) ", ""] {
        sandbox.write(
            "project/.venv/pyvenv.cfg",
            &format!("home = x\nprompt = {prompt}\n"),
        );
        run().agrees();
    }
}

#[test]
fn package_versions() {
    for (file, content, expected) in [
        ("Cargo.toml", "[package]\nversion = \"0.1.0\"", "v0.1.0"),
        (
            "Cargo.toml",
            "[workspace.package]\nversion = \"0.3.0\"",
            "v0.3.0",
        ),
        ("a.nimble", "version = \"0.1.4\"\n", "v0.1.4"),
        ("package.json", "{\"version\": \"v1.2\"}", "v1.2"),
        (
            "package.json",
            "{\"version\": \"0.0.0-development\"}",
            "semantic",
        ),
        (
            "package.json",
            "{\"version\": \"1.2\", \"private\": true}",
            "via",
        ),
        ("deno.jsonc", "{\"version\": \"0.1.0\", /* x */}", "v0.1.0"),
        ("pyproject.toml", "[project]\nversion = \"0.1.0\"", "v0.1.0"),
        (
            "pyproject.toml",
            "[tool.poetry]\nversion = \"0.2.0\"",
            "v0.2.0",
        ),
        ("setup.cfg", "[metadata]\nversion = 0.1.0", "v0.1.0"),
        ("composer.json", "{\"version\": \"1.0.0\"}", "v1.0.0"),
        ("gradle.properties", "x=1\nversion=1.2.3\n", "v1.2.3"),
        ("build.gradle", "version = '0.1.0'\n", "v0.1.0"),
        ("build.gradle.kts", "version \"0.2.0\"\n", "v0.2.0"),
        ("Project.toml", "version = \"0.1.0\"", "v0.1.0"),
        ("mix.exs", "x,\n  version: \"1.2.3\",", "v1.2.3"),
        ("Chart.yaml", "name: x\nversion: 0.2.0\n", "v0.2.0"),
        (
            "pom.xml",
            "<?xml version=\"1.0\"?>\n<project>\n <parent><version>9</version></parent>\n <version>0.3</version>\n</project>",
            "v0.3",
        ),
        (
            "meson.build",
            "project( 'x', 'c',\n  version : '0.1.0' )",
            "v0.1.0",
        ),
        ("shard.yml", "version: 1.2.3\n", "v1.2.3"),
        ("v.mod", "Module {\n\tversion: '1.2.3'\n}", "v1.2.3"),
        ("vpkg.json", "{\"version\": \"0.1.0\"}", "v0.1.0"),
        ("build.sbt", "version := \"1.2.3\"\n", "v1.2.3"),
        ("daml.yaml", "version: 6.5.4\n", "v6.5.4"),
        ("pubspec.yaml", "version: 1.0.0+1\n", "v1.0.0+1"),
        ("DESCRIPTION", "Package: x\nVersion: 1.0\n", "v1.0"),
        ("galaxy.yml", "version: 1.0.0\n", "v1.0.0"),
        ("build.zig.zon", ".{\n .version = \"0.1.0\",", "v0.1.0"),
    ] {
        let sandbox = Sandbox::new();
        sandbox.write(file, content);
        sandbox.run().shows(expected);
    }
}

#[test]
fn unusual_json_documents() {
    let sandbox = Sandbox::new();
    let nested = |depth: usize| {
        format!(
            "{{\"version\": \"1.2\", \"x\": {}{}}}",
            "[".repeat(depth),
            "]".repeat(depth)
        )
    };
    for content in [
        "{\"version\": \"1.2\", \"version\": \"1.3\"}",
        "{\"version\": \"1.2\", \"private\": \"true\"}",
        "{\"version\": \"1.2\", \"x\": 1e999}",
        "{\"version\": \"1.2\", \"x\": 123456789012345678901234567890}",
        "{\"version\": \"1.2\", \"x\": -0.0e-0}",
        "{\"version\": \"1.2\", \"x\": 01}",
        "{\"version\": \"1.2\", \"x\": -}",
        "{\"version\": \"1.2\", \"x\": \"\\ud83d\\ude80\\/\"}",
        "{\"version\": \"1.2\", \"x\": \"\\ud83d\"}",
        "{\"version\": \"1.2\", \"x\": \"\\ude80\"}",
        "{\"version\": \"1.2\", \"x\": \"\n\"}",
        "{\"version\": \"1.2\", \"x\": \"\u{7f}\u{e9}\"}",
        "{\"version\": \"1.2\", \"x\": '1'}",
        "{\"version\": \"1.2\", }",
        "{\"version\": \"1.2\"} x",
        "{\"version\": \"1.2\"} // x",
        "\u{feff}{\"version\": \"1.2\"}",
        "{\"version\": \"\\u0031.2\"}",
        "{\"version\": 1.2}",
        "{\"version\": null}",
        "[\"version\", \"1.2\"]",
        "null",
    ]
    .map(str::to_owned)
    .into_iter()
    .chain([1, 126, 127, 128].map(nested))
    {
        sandbox.write("package.json", &content);
        sandbox.run().agrees();
    }
}

#[test]
fn inherited_cargo_version() {
    let sandbox = Sandbox::new();
    sandbox.write("a/b/Cargo.toml", "[package]\nversion.workspace = true");
    sandbox.run().directory("a/b").agrees();
    sandbox.write("Cargo.toml", "[workspace.package]\nversion = \"0.4.0\"");
    sandbox.run().directory("a/b").shows("v0.4.0");
}

#[test]
fn directories() {
    let sandbox = Sandbox::new();
    sandbox.mkdir("a/b/c/d/e");
    sandbox.mkdir("\u{65e5}\u{672c}/%x $y");
    symlink(sandbox.path("a"), sandbox.path("link")).expect("the link is created");
    for directory in [
        "",
        "a",
        "a/b/c/d/e",
        "\u{65e5}\u{672c}/%x $y",
        "../home",
        "/",
        "/usr/bin",
    ] {
        let directory = if directory.starts_with("../") {
            sandbox.path(directory)
        } else {
            directory.into()
        };
        for config in [
            "",
            "[directory]\ntruncation_length = 2\ntruncation_symbol = \"~~/\"",
            "[directory]\ntruncation_length = 1\nfish_style_pwd_dir_length = 1",
            "[directory]\nread_only = \" x\"\nstyle = \"bold #4CD1E0\"",
            "[directory]\nuse_logical_path = false",
            "[directory.substitutions]\n\"a\" = \"A\"",
        ] {
            sandbox.run().directory(&directory).config(config).agrees();
        }
    }
    sandbox
        .run()
        .directory("a/b")
        .logical("link/b")
        .shows("link/b");
}

#[test]
fn repository_directories() {
    let sandbox = Sandbox::new();
    assert!(sandbox.git(&["init"]));
    sandbox.mkdir("a/b/c/d");
    for directory in ["", "a", "a/b/c/d"] {
        for config in [
            "",
            "[directory]\ntruncate_to_repo = false",
            "[directory]\nrepo_root_style = \"red\"\nbefore_repo_root_style = \"blue\"",
        ] {
            sandbox.run().directory(directory).config(config).agrees();
        }
    }
}

#[test]
fn repository_changes() {
    let sandbox = Sandbox::new();
    assert!(sandbox.git(&["init"]));
    sandbox.run().shows("main");
    sandbox.commit("a", "1\n2\n3\n4\n");
    sandbox.commit("b", "x\n");
    sandbox.run().shows("main");
    sandbox.write("new", "");
    sandbox.run().shows("[?]");
    sandbox.write("a", "changed\n");
    sandbox.run().shows("[!?]");
    assert!(sandbox.git(&["add", "a"]));
    sandbox.run().shows("[+?]");
    assert!(sandbox.git(&["mv", "b", "c"]));
    sandbox.run().shows("\u{bb}");
    sandbox
        .run()
        .config(
            "[git_status]\nstaged = \"+$count\"\nuntracked = \"?$count\"\nrenamed = \"r$count\"",
        )
        .shows("r1");
    assert!(sandbox.git(&["stash"]));
    sandbox.run().shows("$");
    std::fs::remove_file(sandbox.path("a")).expect("the file is removed");
    sandbox.run().shows("\u{2718}");
    assert!(sandbox.git(&["checkout", "--detach"]));
    sandbox.run().shows("HEAD");
    assert!(sandbox.git(&["tag", "v1"]));
    sandbox
        .run()
        .config("[git_commit]\ntag_disabled = false")
        .agrees();
    sandbox
        .run()
        .config("[git_commit]\nonly_detached = false\ncommit_hash_length = 12")
        .agrees();
}

#[test]
fn repository_change_counts() {
    let sandbox = Sandbox::new();
    let run = || {
        sandbox.run().config(
            "[git_status]\nformat = \"$all_status \"\nconflicted = \"c$count\"\ndeleted = \"d$count\"\nrenamed = \"r$count\"\nmodified = \"m$count\"\nstaged = \"a$count\"\ntypechanged = \"t$count\"\nuntracked = \"u$count\"",
        )
    };
    assert!(sandbox.git(&["init"]));
    for file in ["deleted", "gone", "kind", "mode", "modified", "old/a"] {
        sandbox.write(file, &format!("{file}\n{}", "line\n".repeat(20)));
    }
    sandbox.write("sub/.gitignore", "!b.log\nlocal\n");
    sandbox.write(".gitattributes", "*.crlf text\n");
    sandbox.write("a.crlf", "1\n2\n");
    sandbox.commit(
        ".gitignore",
        "*.log\n/build/\nlogs/**/debug\n\\#x\n*.[oa]\n",
    );
    run().agrees();
    for file in [
        "#x",
        "a.log",
        "a.o",
        "build/a",
        "logs/a/b/debug",
        "logs/debug",
        "logs/other",
        "sub/a.log",
        "sub/b.log",
        "sub/build/a",
        "sub/local/a",
        "sub/new/a",
        "sub/new/b",
    ] {
        sandbox.write(file, "");
    }
    run().shows("u5");
    fs::create_dir(sandbox.path("new")).expect("the folder is created");
    assert!(sandbox.git(&["mv", "old/a", "new/a"]) && sandbox.git(&["rm", "gone"]));
    sandbox.write("added", "added\n");
    assert!(sandbox.git(&["add", "added"]));
    run().shows("d1r1a1u5");
    fs::remove_file(sandbox.path("deleted")).expect("the file is removed");
    fs::remove_file(sandbox.path("kind")).expect("the file is removed");
    symlink("modified", sandbox.path("kind")).expect("the link is created");
    fs::set_permissions(sandbox.path("mode"), fs::Permissions::from_mode(0o755))
        .expect("the file is executable");
    sandbox.write("modified", "modified\n");
    sandbox.write("a.crlf", "1\r\n2\r\n");
    run().agrees();
}

#[test]
fn repository_upstream() {
    let sandbox = Sandbox::new();
    assert!(sandbox.git(&["init"]));
    sandbox.commit("a", "1");
    assert!(sandbox.git(&["init", "--bare", "../remote"]));
    let remote = sandbox.path("../remote");
    assert!(sandbox.git(&["remote", "add", "origin", &remote.to_string_lossy()]));
    assert!(sandbox.git(&["push", "-u", "origin", "main"]));
    let config = "[git_branch]\nformat = \"$branch:$remote_name/$remote_branch \"\n[git_status]\nahead = \"a$count\"\nbehind = \"b$count\"\ndiverged = \"d$ahead_count/$behind_count\"\nup_to_date = \"u\"";
    sandbox.run().config(config).shows("[u]");
    sandbox.commit("b", "1");
    sandbox.run().shows("\u{21e1}");
    sandbox.run().config(config).shows("a1");
    assert!(sandbox.git(&["push"]) && sandbox.git(&["reset", "--hard", "HEAD~1"]));
    sandbox.run().config(config).shows("b1");
    sandbox.commit("c", "1");
    sandbox.run().config(config).shows("d1/1");
    assert!(sandbox.git(&["pack-refs", "--all"]));
    sandbox.run().config(config).shows("d1/1");
}

#[test]
fn repository_states() {
    let sandbox = Sandbox::new();
    assert!(sandbox.git(&["init"]));
    sandbox.commit("a", "1");
    assert!(sandbox.git(&["checkout", "-b", "other"]));
    sandbox.commit("a", "2");
    assert!(sandbox.git(&["checkout", "main"]));
    sandbox.commit("a", "3");
    assert!(!sandbox.git(&["merge", "other"]));
    sandbox.run().shows("MERGING");
    assert!(sandbox.git(&["merge", "--abort"]));
    assert!(!sandbox.git(&["rebase", "other"]));
    sandbox.run().shows("REBASING");
    assert!(sandbox.git(&["rebase", "--abort"]));
    assert!(!sandbox.git(&["cherry-pick", "other"]));
    sandbox.run().shows("CHERRY-PICKING");
    assert!(sandbox.git(&["cherry-pick", "--abort"]));
    assert!(sandbox.git(&["bisect", "start"]));
    sandbox.run().shows("BISECTING");
}

#[test]
fn linked_worktree() {
    let sandbox = Sandbox::new();
    assert!(sandbox.git(&["init"]));
    sandbox.commit("a", "1");
    assert!(sandbox.git(&["worktree", "add", "-b", "other", "../linked"]));
    sandbox
        .run()
        .directory(sandbox.path("../linked"))
        .shows("other");
}

#[test]
fn reftable_repository() {
    let sandbox = Sandbox::new();
    if !sandbox.git(&["init", "--ref-format=reftable"]) {
        return;
    }
    sandbox.commit("a", "1");
    sandbox.run().agrees();
    assert!(sandbox.git(&["checkout", "--detach"]));
    sandbox.run().agrees();
}

#[test]
fn command_results() {
    let sandbox = Sandbox::new();
    for arguments in [
        &["--cmd-duration=1999"][..],
        &["--cmd-duration=2000"],
        &["--cmd-duration=3723004"],
        &["--cmd-duration=90061000"],
        &["--jobs=1"],
        &["--jobs=2"],
        &["--status=1"],
        &["--status=130"],
        &["--status=0", "--keymap=vicmd"],
        &["--status=1", "--keymap=default"],
        &["--keymap=visual"],
        &["--keymap=replace_one"],
        &["--continuation"],
        &["--terminal-width=20"],
    ] {
        sandbox.run().arguments(arguments).agrees();
        sandbox
            .run()
            .arguments(arguments)
            .config("add_newline = false\n[cmd_duration]\nshow_milliseconds = true\nmin_time = 0\n[character]\nerror_symbol = \"[x](bold red)\"\n[jobs]\nnumber_threshold = 1")
            .agrees();
    }
}

fn bash_session(shell: &str, session: &str, expected: &[&str]) {
    Sandbox::new()
        .run()
        .config("[cmd_duration]\nmin_time = 0\n[username]\ndisabled = true")
        .shell_shows(
            &[shell, "-c"],
            &format!(
                "start() {{ (( BASH_VERSINFO[0] < 5 )) || printf '%s' \"${{PS0@P}}\"; }}\nfinish() {{ eval \"$PROMPT_COMMAND\"; printf '%s\\n' \"$PS1\"; }}\n{session}"
            ),
            expected,
        );
}

const BASH_ALONE: &str = r#"
eval "$(PROGRAM init bash)"
eval "$(PROGRAM init bash)"
finish >/dev/null
start; false; finish
start; sleep 1; true; finish
finish
{ sleep 5 & sleep 5 & } >/dev/null 2>&1
start; true; finish
printf '%s\n' "$PS2"
"#;

const BASH_WITH_HOOKS: &str = r#"
PROMPT_COMMAND='echo "status $?"'
PS0='started '
trap '[[ $BASH_COMMAND != "echo one two" ]] || echo trapped' DEBUG
eval "$(PROGRAM init bash)"
finish >/dev/null
start; false; finish
start; echo one two; echo "last $_"; finish
"#;

const SHOWN_ALONE: &[&str] = &["1s", "\u{2726}2"];
const SHOWN_WITH_HOOKS: &[&str] = &["status 1", "trapped\none two\nlast two\nstatus 0"];

#[test]
fn bash_integration() {
    bash_session("bash", BASH_ALONE, SHOWN_ALONE);
}

#[test]
fn bash_integration_with_hooks() {
    bash_session("bash", BASH_WITH_HOOKS, SHOWN_WITH_HOOKS);
}

#[test]
fn system_bash_integration() {
    bash_session("/bin/bash", BASH_ALONE, SHOWN_ALONE);
}

#[test]
fn system_bash_integration_with_hooks() {
    bash_session("/bin/bash", BASH_WITH_HOOKS, SHOWN_WITH_HOOKS);
}

#[test]
fn fish_integration() {
    Sandbox::new()
        .run()
        .shell_shows(
            &["fish", "--no-config", "-c"],
            "PROGRAM init fish | source; set CMD_DURATION 5000; false; fish_prompt; echo; true; fish_prompt",
            &["5s"],
        );
}

#[test]
fn zsh_integration() {
    Sandbox::new()
        .run()
        .config("[cmd_duration]\nmin_time = 0\n[username]\ndisabled = true")
        .shell_shows(
            &["zsh", "-f", "-c"],
            "eval \"$(PROGRAM init zsh)\"; print -P -- \"$PROMPT\"; $preexec_functions[-1]; false; $precmd_functions[-1]; print -P -- \"$PROMPT\"; print -P -- \"$PROMPT2\"",
            &["0s"],
        );
}

#[test]
fn unusual_configurations() {
    let sandbox = Sandbox::new();
    sandbox.write("a.zig", "");
    sandbox.program("zig", "0.6.0", "");
    for config in [
        "format = \"$directory$character\"",
        "format = \"[a]($style)\\\\$x[b](fg:red bg:#00ff00 underline)[c](prev_fg)$all\"",
        "format = \"[\"",
        "format = \"(x$zig)(y$golang) %{z%} `w`\"",
        "invalid",
        "palette = \"p\"\n[palettes.p]\nx = \"#123456\"\n[zig]\nstyle = \"bold x\"",
        "[zig]\nstyle = \"invalid\"",
        "[zig]\nformat = \"[$symbol](blink italic dimmed strikethrough 300) $version\"",
        "[zig]\nsymbol = \"[z](green) \"",
        "[zig]\ndisabled = true",
        "[zig]\nformat = 1",
        "[line_break]\ndisabled = true",
    ] {
        sandbox.run().config(config).agrees();
    }
}

#[test]
fn google_cloud() {
    let sandbox = Sandbox::new();
    sandbox.write("../home/.config/gcloud/active_config", "default");
    sandbox.write(
        "../home/.config/gcloud/configurations/config_default",
        "[core]\naccount = foo@example.com\nproject = bar\n[compute]\nregion = asia-northeast1\n",
    );
    sandbox.run().shows("foo@example.com(asia-northeast1)");
    let config = "[gcloud]\nformat = \"on [$symbol$account(@$domain)(\\\\($project\\\\))]($style) \"\n[gcloud.project_aliases]\nbar = \"b\"";
    sandbox.run().config(config).shows("foo@example.com(b)");
    sandbox
        .run()
        .config(config)
        .env("CLOUDSDK_CORE_PROJECT", "other")
        .shows("(other)");
}

#[test]
fn battery() {
    let sandbox = Sandbox::new();
    sandbox.run().agrees();
    for threshold in [0, 50, 99, 100] {
        sandbox
            .run()
            .config(&format!(
                "[[battery.display]]\nthreshold = {threshold}\nstyle = \"bold yellow\""
            ))
            .agrees();
    }
}

#[test]
fn amazon_web_services() {
    let sandbox = Sandbox::new();
    sandbox.write(
        "../home/.aws/config",
        "[default]\nregion = us-east-1\ncredential_process = x\n\n[profile a]\nregion = us-east-2\nsource_profile = b\n\n[profile c]\nregion = us-west-1\n\n[profile sso]\nregion = eu-west-1\nsso_session = s\n",
    );
    sandbox.write(
        "../home/.aws/credentials",
        "[b]\naws_access_key_id = x\n\n[d]\naws_access_key_id = x\nexpiration = 2020-01-01T00:00:00Z\n",
    );
    sandbox.write(
        &format!("../home/.aws/sso/cache/{}.json", hex_digest(b"s")),
        "{\"expiresAt\": \"2020-01-01T00:00:00Z\"}",
    );
    sandbox.run().shows("(us-east-1)");
    for (profile, expected) in [
        ("a", "a (us-east-2)"),
        ("d", "d [X]"),
        ("sso", "sso (eu-west-1) [X]"),
    ] {
        sandbox.run().env("AWS_PROFILE", profile).shows(expected);
    }
    for profile in ["c", "default", "missing", ""] {
        sandbox.run().env("AWS_PROFILE", profile).agrees();
    }
    sandbox
        .run()
        .config("[aws]\nforce_display = true\nstyle = \"blue\"\n[aws.region_aliases]\nus-west-1 = \"west\"\n[aws.profile_aliases]\nc = \"alias\"")
        .env("AWS_PROFILE", "c")
        .shows("alias (west)");
}

#[test]
fn credential_expirations() {
    let sandbox = Sandbox::new();
    let run = |time: &str| {
        sandbox
            .run()
            .config("[aws]\nformat = \"<$region($duration)>\"")
            .env("AWS_REGION", "r")
            .env("AWS_ACCESS_KEY_ID", "x")
            .env("AWS_SESSION_EXPIRATION", time)
    };
    run("2020-01-01T00:00:00Z").shows("<rX>");
    for time in [
        "2999-01-01T00:00:00Z",
        "2999-01-01t00:00:00z",
        "2999-01-01 00:00:00Z",
        "2999-01-01T00:00Z",
        "2999-01-01T00Z",
        "29990101T000000Z",
        "2999-01-01T23:59:60Z",
        "2999-01-01T00:00:00.5Z",
        "2999-01-01T00:00:00,123456789Z",
        "2999-01-01T00:00:00+09:00",
        "2999-01-01T00:00:00-0930",
        "2999-01-01T00:00:00+09",
        "2999-01-01T00:00:00-09:30:15",
        "9999-12-30T22:00:00Z",
    ] {
        run(time).shows("s>");
    }
    for time in [
        "",
        "x",
        "2999-01-01",
        "2999-01-01T00:00:00",
        "2999-02-29T00:00:00Z",
        "2999-01-01T24:00:00Z",
        "2999-01-01T00:00:00.Z",
        "2999-01-01T00:00:00.1234567890Z",
        "2999-01-01T00:00:00+26:00",
        "2999-01-01T00:00:00Z ",
        "9999-12-30T22:00:01Z",
    ] {
        run(time).shows("<r>");
    }
}

#[test]
fn environments_from_variables() {
    let sandbox = Sandbox::new();
    for (variables, config, expected) in [
        (
            &[("CONDA_DEFAULT_ENV", "/opt/astronauts")][..],
            "",
            " astronauts",
        ),
        (
            &[("CONDA_DEFAULT_ENV", "/opt/astronauts")],
            "[conda]\ntruncation_length = 2",
            "opt/astronauts",
        ),
        (
            &[("CONDA_DEFAULT_ENV", "base")],
            "[conda]\nignore_base = false",
            "base",
        ),
        (&[("GUIX_ENVIRONMENT", "x")], "", "\u{1f403}"),
        (
            &[("GUIX_ENVIRONMENT", "x")],
            "[guix_shell]\nsymbol = \"[a](red)[b]($style)\"",
            "a",
        ),
        (&[("IN_NIX_SHELL", "impure")], "", "impure"),
        (
            &[("IN_NIX_SHELL", "pure"), ("name", "starship")],
            "",
            "pure (starship)",
        ),
        (
            &[("IN_NIX_SHELL", "pure"), ("NIX_SHELL_LEVEL", "2")],
            "[nix_shell]\npure_msg = \"[p](red)$level\"",
            "2",
        ),
        (
            &[("PATH", "/bin:/nix/store/x/bin")],
            "[nix_shell]\nheuristic = true\nunknown_msg = \"unknown\"",
            "unknown",
        ),
        (
            &[("MESON_DEVENV", "1"), ("MESON_PROJECT_NAME", "starship")],
            "",
            "starship",
        ),
        (
            &[("MESON_DEVENV", "1"), ("MESON_PROJECT_NAME", "starship")],
            "[meson]\ntruncation_length = 4\ntruncation_symbol = \"~x\"",
            "star~",
        ),
    ] {
        variables
            .iter()
            .fold(sandbox.run().config(config), |run, (name, value)| {
                run.env(name, value)
            })
            .shows(expected);
    }
    for variables in [
        &[("CONDA_DEFAULT_ENV", "base")][..],
        &[("CONDA_DEFAULT_ENV", " ")],
        &[("CONDA_DEFAULT_ENV", "x"), ("PIXI_ENVIRONMENT_NAME", "x")],
        &[("IN_NIX_SHELL", "1")],
        &[("PATH", "/bin:/nix/store/x/bin")],
        &[("MESON_DEVENV", "0"), ("MESON_PROJECT_NAME", "x")],
        &[("MESON_DEVENV", "1"), ("MESON_PROJECT_NAME", " ")],
    ] {
        variables
            .iter()
            .fold(
                sandbox.run().config("[pixi]\ndisabled = true"),
                |run, (name, value)| run.env(name, value),
            )
            .agrees();
    }
}

#[test]
fn docker_contexts() {
    let sandbox = Sandbox::new();
    sandbox.write(
        "../home/.docker/config.json",
        "{\"currentContext\": \"starship\"}",
    );
    sandbox.write("../other/config.json", "{\"currentContext\": \"default\"}");
    sandbox.run().agrees();
    sandbox.write("compose.yaml", "");
    sandbox.run().shows(" starship");
    sandbox.run().env("DOCKER_CONTEXT", "x").shows(" x");
    sandbox.run().env("DOCKER_HOST", "unix:///x").agrees();
    sandbox
        .run()
        .env("DOCKER_CONFIG", sandbox.path("../other"))
        .agrees();
}

#[test]
fn hostnames() {
    let sandbox = Sandbox::new();
    let run = |config: &str| {
        sandbox.run().config(&format!(
            "[username]\ndisabled = true\n[hostname]\n{config}"
        ))
    };
    run("").agrees();
    for variable in ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"] {
        run("").env(variable, "x").shows("\u{1f310} ");
    }
    for config in [
        "ssh_only = false",
        "ssh_only = false\ntrim_at = \"\"",
        "ssh_symbol = \"<$hostname>\"",
        "detect_env_vars = [\"SSH_TTY\"]",
    ] {
        run(config).env("SSH_TTY", "x").shows(" in ");
    }
    run("ssh_only = false").shows(" in ");
    run("detect_env_vars = [\"SSH_CLIENT\"]")
        .env("SSH_TTY", "x")
        .agrees();
}

#[test]
fn memory() {
    let sandbox = Sandbox::new();
    let config = "[memory_usage]\nthreshold = 0\nformat = \"<$ram|$ram_pct|($swap)|($swap_pct)>\"";
    sandbox.run().config(config).agrees();
    sandbox
        .run()
        .config(&format!("{config}\ndisabled = false"))
        .allows_drift()
        .shows("iB/");
    sandbox
        .run()
        .config("[memory_usage]\nthreshold = 101\ndisabled = false")
        .agrees();
}

#[test]
fn operating_system() {
    let sandbox = Sandbox::new();
    for config in [
        "",
        "disabled = false",
        "disabled = false\nsymbols = { Macos = \"m\", MacOS = \"x\" }",
    ] {
        sandbox.run().config(&format!("[os]\n{config}")).agrees();
    }
    for config in [
        "format = \"<$type|$name|($version)|($codename)|($edition)>\"",
        "format = \"<$symbol>\"\nsymbols = { Macos = \"m\", Ubuntu = \"u\", RaspberryPiOS = \"r\" }",
    ] {
        sandbox
            .run()
            .config(&format!("[os]\ndisabled = false\n{config}"))
            .shows("<");
    }
}

#[test]
fn other_version_control_systems() {
    let sandbox = Sandbox::new();
    sandbox.mkdir("sub");
    sandbox.write(".fslckout", "");
    sandbox.write(".hg/branch", " feature \n");
    sandbox.write(".hg/topic", "topic\n");
    sandbox.mkdir(".pijul");
    sandbox.program("fossil", "topic-932\n", "");
    sandbox.program("pijul", "  main\n* tributary-48198\n", "");
    sandbox.run().agrees();
    for (module, expected, truncated) in [
        ("fossil_branch", "topic-932", "topi~"),
        ("hg_branch", "feature:topic", "feat~:topi~"),
        ("pijul_channel", "tributary-48198", "trib~"),
    ] {
        let config = format!("[{module}]\ndisabled = false\n");
        sandbox
            .run()
            .directory("sub")
            .config(&config)
            .shows(expected);
        sandbox
            .run()
            .config(&format!(
                "{config}truncation_length = 4\ntruncation_symbol = \"~x\""
            ))
            .shows(truncated);
        sandbox
            .run()
            .config(&format!("{config}truncation_length = 0"))
            .shows(expected);
    }
    sandbox.write(".hg/bookmarks.current", "bookmark");
    sandbox
        .run()
        .config("[hg_branch]\ndisabled = false")
        .shows("bookmark:topic");
}

fn installed_document() -> Option<String> {
    let path = PathBuf::from(env::var_os("HOME")?).join(".config/starship.toml");
    Some(format!(
        "command_timeout = 10000\n{}",
        fs::read_to_string(path).ok()?
    ))
}

fn installed_versions(file: &str, version_file: &str, versions: [&str; 4]) {
    let sandbox = Sandbox::new();
    let document = installed_document().unwrap_or_default();
    sandbox.write(&format!("sub/{file}"), "");
    for version in versions {
        sandbox.write(version_file, version);
        sandbox
            .run()
            .real()
            .config(&document)
            .directory("sub")
            .agrees();
    }
}

#[test]
fn installed_go_versions() {
    installed_versions("a.go", ".go-version", ["1.27.3", "1.27", "9.9.9", "system"]);
}

#[test]
fn installed_node_versions() {
    installed_versions(
        "a.js",
        ".node-version",
        ["24.10.0", "v24.10.0", "9.9.9", ""],
    );
}

#[test]
fn installed_python_versions() {
    installed_versions(
        "a.py",
        ".python-version",
        ["3.13.1", "3.13", "9.9.9", "system"],
    );
}

#[test]
fn installed_symbols() {
    let Some(document) = installed_document() else {
        return;
    };
    let document = [
        ("fossil_branch", "disabled = false"),
        ("git_commit", "tag_disabled = false"),
        ("hg_branch", "disabled = false"),
        ("memory_usage", "disabled = false\nthreshold = 0"),
        ("pijul_channel", "disabled = false"),
    ]
    .into_iter()
    .fold(
        document.replace("disabled = true", "disabled = false"),
        |document, (name, settings)| {
            document.replace(&format!("[{name}]\n"), &format!("[{name}]\n{settings}\n"))
        },
    );
    let document = format!("{document}\n[os]\ndisabled = false\n[username]\ndisabled = true\n");

    let sandbox = Sandbox::new();
    for (file, program, output) in LANGUAGES.iter().filter(|(file, ..)| *file != "bun.lock") {
        sandbox.write(file, "");
        sandbox.program(program, output, "");
    }
    for (file, content) in [
        (".fslckout", ""),
        (".hg/branch", "x"),
        (".pijul/x", ""),
        ("Dockerfile", ""),
        (
            "gradle/wrapper/gradle-wrapper.properties",
            "distributionUrl=https\\://x/gradle-7.5.1-bin.zip\n",
        ),
        ("../home/.config/gcloud/active_config", "default"),
        (
            "../home/.config/gcloud/configurations/config_default",
            "[core]\naccount = foo@example.com\nproject = bar\n",
        ),
    ] {
        sandbox.write(file, content);
    }
    sandbox.program("fossil", "x\n", "");
    sandbox.program("pijul", "* x\n", "");
    assert!(sandbox.git(&["init"]));
    sandbox.commit(
        "Cargo.toml",
        "[package]\nname = \"x\"\nversion = \"1.2.3\"\n",
    );
    assert!(sandbox.git(&["tag", "v1"]) && sandbox.git(&["switch", "--detach"]));

    let mut symbols: Vec<&str> = document
        .lines()
        .filter_map(|line| line.split_once("symbol = \"")?.1.strip_suffix('"'))
        .collect();
    if cfg!(target_os = "macos") {
        symbols.extend(
            document
                .lines()
                .filter_map(|line| line.strip_prefix("Macos = \"")?.strip_suffix('"')),
        );
    }
    [
        ("AWS_PROFILE", "x"),
        ("AWS_ACCESS_KEY_ID", "x"),
        ("CONDA_DEFAULT_ENV", "x"),
        ("DOCKER_CONTEXT", "x"),
        ("GUIX_ENVIRONMENT", "x"),
        ("IN_NIX_SHELL", "pure"),
        ("MESON_DEVENV", "1"),
        ("MESON_PROJECT_NAME", "x"),
        ("SSH_TTY", "x"),
    ]
    .into_iter()
    .fold(sandbox.run().config(&document), |run, (name, value)| {
        run.env(name, value)
    })
    .shows_all(&symbols);

    let read_only: Vec<&str> = document
        .lines()
        .filter_map(|line| line.strip_prefix("read_only = \"")?.strip_suffix('"'))
        .collect();
    sandbox
        .run()
        .config(&document)
        .directory("/usr")
        .shows_all(&read_only);
}

#[test]
fn installed_configuration_and_tools() {
    let sandbox = Sandbox::new();
    assert!(sandbox.git(&["init"]));
    for file in ["main.rs", "main.go", "package.json", "main.py"] {
        sandbox.write(file, "{\"version\": \"1.2.3\"}");
    }
    sandbox
        .run()
        .real()
        .config(&installed_document().unwrap_or_default())
        .arguments(&["--cmd-duration=5000", "--status=1", "--jobs=1"])
        .agrees();
    sandbox
        .run()
        .real()
        .directory(env!("CARGO_MANIFEST_DIR"))
        .agrees();
}
