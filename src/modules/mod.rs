use crate::context::Context;
use crate::segment::Segment;

mod aws;
mod battery;
mod cc;
mod character;
mod cmd_duration;
mod conda;
mod directory;
mod docker_context;
mod dotnet;
mod elixir;
mod fossil_branch;
mod gcloud;
mod git_branch;
mod git_commit;
mod git_state;
mod git_status;
mod golang;
mod gradle;
mod guix_shell;
mod haskell;
mod hg_branch;
mod hostname;
mod jobs;
mod kotlin;
mod language;
mod languages;
mod line_break;
mod lua;
mod maven;
mod memory_usage;
mod meson;
mod mojo;
mod nix_shell;
mod nodejs;
mod ocaml;
mod odin;
mod os;
mod package;
mod pijul_channel;
mod pulumi;
mod python;
mod raku;
mod ruby;
mod rust;
mod solidity;
mod terraform;

use cc::{c, cpp, fortran};
use languages::{
    buf, bun, cmake, cobol, crystal, daml, dart, deno, elm, erlang, fennel, gleam, haxe, helm,
    java, julia, nim, opa, perl, php, purescript, quarto, red, rlang, scala, swift, typst, vagrant,
    vlang, xmake, zig,
};

pub struct Module {
    pub name: &'static str,
    pub detect: fn(&Context) -> Verdict,
    pub render: fn(&Context) -> Option<Vec<Segment>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Hidden,
    Ready,
    NeedsCommand,
}

macro_rules! modules {
    ($($name:ident),* $(,)?) => {
        pub static ALL: &[Module] = &[
            $(Module {
                name: stringify!($name),
                detect: $name::detect,
                render: $name::render,
            }),*
        ];
    };
}

modules!(
    hostname,
    directory,
    fossil_branch,
    git_branch,
    git_commit,
    git_state,
    git_status,
    hg_branch,
    pijul_channel,
    docker_context,
    package,
    bun,
    c,
    cmake,
    cobol,
    cpp,
    daml,
    dart,
    deno,
    dotnet,
    elixir,
    elm,
    erlang,
    fennel,
    fortran,
    gleam,
    golang,
    gradle,
    haskell,
    haxe,
    helm,
    java,
    julia,
    kotlin,
    lua,
    maven,
    mojo,
    nim,
    nodejs,
    ocaml,
    odin,
    opa,
    perl,
    php,
    pulumi,
    purescript,
    python,
    quarto,
    raku,
    rlang,
    red,
    ruby,
    rust,
    scala,
    solidity,
    swift,
    terraform,
    typst,
    vlang,
    vagrant,
    xmake,
    zig,
    buf,
    guix_shell,
    nix_shell,
    conda,
    meson,
    memory_usage,
    aws,
    gcloud,
    crystal,
    cmd_duration,
    line_break,
    jobs,
    battery,
    os,
    character,
);

pub fn find(name: &str) -> Option<&'static Module> {
    ALL.iter().find(|module| module.name == name)
}
