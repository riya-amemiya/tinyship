use crate::config::Reader;
use crate::context::Context;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings, word};
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "lua",
    symbol: "\u{1f319} ",
    style: "bold blue",
    extensions: &["lua"],
    files: &[".lua-version"],
    folders: &["lua"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, &'a str) {
    (LANGUAGE.read(reader), reader.str("lua_binary", "lua"))
}

pub fn detect(ctx: &Context) -> Verdict {
    ctx.config.module(LANGUAGE.name, read).0.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, binary) = ctx.config.module(LANGUAGE.name, read);
    settings.render(ctx, &|variable| match variable {
        "version" => settings.version(&word(&ctx.exec(binary, &["-v"])?.into_text(), 1)?),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    #[test]
    fn either_binary_is_used() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("main.lua"))?;
        let render = |config: &str| {
            ModuleRenderer::new("lua")
                .path(dir.path())
                .cmd(
                    "lua -v",
                    Some(Output {
                        stdout: "Lua 5.4.0  Copyright (C) 1994-2020 Lua.org\n".to_owned(),
                        stderr: String::new(),
                    }),
                )
                .cmd(
                    "luajit -v",
                    Some(Output {
                        stdout: String::new(),
                        stderr: "LuaJIT 2.0.5 -- Copyright\n".to_owned(),
                    }),
                )
                .config(config)
                .collect()
        };
        assert_eq!(
            render("").as_deref(),
            Some("via \x1b[1;34m\u{1f319} v5.4.0 \x1b[0m")
        );
        assert_eq!(
            render("[lua]\nlua_binary = \"luajit\"\nformat = \"$version\"").as_deref(),
            Some("v2.0.5")
        );
        Ok(())
    }
}
