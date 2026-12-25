use crate::context::Context;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::Language;
use crate::segment::Segment;
use crate::yaml::{self, Field};

const LANGUAGE: Language = Language {
    name: "haskell",
    symbol: "\u{3bb} ",
    style: "bold purple",
    extensions: &["hs", "cabal", "hs-boot"],
    files: &["stack.yaml", "cabal.project"],
    ..Language::DEFAULT
};

fn snapshot(ctx: &Context) -> Option<String> {
    let content = ctx.read_file_from_pwd("stack.yaml")?;
    let name = [
        yaml::field(&content, &["resolver"])?,
        yaml::field(&content, &["snapshot"])?,
    ]
    .into_iter()
    .find_map(|field| match field {
        Field::Text(name) => Some(name),
        _ => None,
    });
    Some(
        name.filter(|name| {
            ["lts", "nightly", "ghc"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
        .unwrap_or_else(|| "<custom snapshot>".to_owned()),
    )
}

fn ghc_version(ctx: &Context) -> Option<String> {
    Some(
        ctx.exec("ghc", &["--numeric-version"])?
            .stdout
            .trim()
            .to_owned(),
    )
}

pub fn detect(ctx: &Context) -> Verdict {
    LANGUAGE.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    LANGUAGE.settings(ctx).render(ctx, &|variable| {
        match variable {
            "version" => snapshot(ctx).or_else(|| ghc_version(ctx)),
            "ghc_version" => ghc_version(ctx),
            "snapshot" => snapshot(ctx),
            _ => None,
        }
        .map(Value::Text)
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn render(file: &str, content: &str, config: &str) -> io::Result<Option<String>> {
        let dir = TempDir::new()?;
        fs::write(dir.path().join(file), content)?;
        Ok(ModuleRenderer::new("haskell")
            .path(dir.path())
            .cmd(
                "ghc --numeric-version",
                Some(Output {
                    stdout: "9.2.1\n".to_owned(),
                    stderr: String::new(),
                }),
            )
            .config(config)
            .collect())
    }

    #[test]
    fn compiler_version_is_shown() -> io::Result<()> {
        assert_eq!(
            render("a.hs", "", "")?.as_deref(),
            Some("via \x1b[1;35m\u{3bb} 9.2.1 \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn stack_snapshot_is_preferred() -> io::Result<()> {
        let config = "[haskell]\nformat = \"$version|$snapshot|$ghc_version\"";
        for (content, expected) in [
            ("resolver: lts-18.12\n", "lts-18.12"),
            ("snapshot: nightly-2011-11-11\n", "nightly-2011-11-11"),
            ("resolver:\n  url: x\nsnapshot: ghc-8.10.7\n", "ghc-8.10.7"),
            ("resolver: https://x\n", "<custom snapshot>"),
            ("packages: []\n", "<custom snapshot>"),
        ] {
            assert_eq!(
                render("stack.yaml", content, config)?,
                Some(format!("{expected}|{expected}|9.2.1"))
            );
        }
        Ok(())
    }
}
