use std::cell::LazyCell;

use crate::context::Context;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::Language;
use crate::segment::Segment;
use crate::semver::Version;

struct Compiled {
    language: Language,
    disabled: bool,
    commands: &'static [&'static [&'static str]],
    compilers: [(&'static str, &'static str); 2],
}

const C: Compiled = Compiled {
    language: Language {
        name: "c",
        format: "via [$symbol($version(-$name) )]($style)",
        symbol: "C ",
        style: "149 bold",
        extensions: &["c", "h"],
        ..Language::DEFAULT
    },
    disabled: false,
    commands: &[
        &["cc", "--version"],
        &["gcc", "--version"],
        &["clang", "--version"],
    ],
    compilers: [("clang", "clang"), ("gcc", "Free Software Foundation")],
};

const CPP: Compiled = Compiled {
    language: Language {
        name: "cpp",
        format: "via [$symbol($version(-$name) )]($style)",
        symbol: "C++ ",
        style: "149 bold",
        extensions: &["cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx", "h++", "tcc"],
        ..Language::DEFAULT
    },
    disabled: true,
    commands: &[
        &["c++", "--version"],
        &["g++", "--version"],
        &["clang++", "--version"],
    ],
    compilers: [("clang++", "clang"), ("g++", "Free Software Foundation")],
};

const FORTRAN: Compiled = Compiled {
    language: Language {
        name: "fortran",
        format: "via [$symbol($version(-$name) )]($style)",
        version_format: "${raw}",
        symbol: "\u{1f175}  ",
        style: "bold purple",
        extensions: &[
            "f", "F", "for", "FOR", "ftn", "FTN", "f77", "F77", "f90", "F90", "f95", "F95", "f03",
            "F03", "f08", "F08", "f18", "F18",
        ],
        files: &["fpm.toml"],
        ..Language::DEFAULT
    },
    disabled: false,
    commands: &[
        &["gfortran", "--version"],
        &["flang", "--version"],
        &["flang-new", "--version"],
    ],
    compilers: [("gfortran", "GNU"), ("flang", "flang")],
};

impl Compiled {
    fn detect(&self, ctx: &Context) -> Verdict {
        let (disabled, settings) = ctx.config.module(self.language.name, |reader| {
            reader.str_lists("commands", self.commands);
            (
                reader.bool("disabled", self.disabled),
                self.language.read(reader),
            )
        });
        if disabled {
            Verdict::Hidden
        } else {
            settings.detect(ctx)
        }
    }

    fn render(&self, ctx: &Context) -> Option<Vec<Segment>> {
        let (commands, settings) = ctx.config.module(self.language.name, |reader| {
            (
                reader.str_lists("commands", self.commands),
                self.language.read(reader),
            )
        });
        let output = LazyCell::new(|| Some(ctx.exec_first(&commands)?.stdout));
        settings.render(ctx, &|variable| match variable {
            "name" => self
                .compilers
                .iter()
                .find(|(_, hint)| output.as_ref().is_some_and(|output| output.contains(hint)))
                .map(|(name, _)| Value::Text((*name).to_owned())),
            "version" => settings.version(
                output
                    .as_ref()?
                    .split_whitespace()
                    .find(|word| Version::parse(word).is_some())?,
            ),
            _ => None,
        })
    }
}

macro_rules! compiled {
    ($($name:ident => $compiled:ident),*) => {
        $(pub mod $name {
            use crate::context::Context;
            use crate::modules::Verdict;
            use crate::segment::Segment;

            pub fn detect(ctx: &Context) -> Verdict {
                super::$compiled.detect(ctx)
            }

            pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
                super::$compiled.render(ctx)
            }
        })*
    };
}

compiled!(c => C, cpp => CPP, fortran => FORTRAN);

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn render(
        name: &'static str,
        file: &str,
        command: &str,
        output: &str,
        config: &str,
    ) -> io::Result<Option<String>> {
        let dir = TempDir::new()?;
        File::create(dir.path().join(file))?;
        Ok(ModuleRenderer::new(name)
            .path(dir.path())
            .cmd(
                command,
                Some(Output {
                    stdout: output.to_owned(),
                    stderr: String::new(),
                }),
            )
            .config(&format!("[{name}]\n{config}"))
            .collect())
    }

    #[test]
    fn clang_is_recognised() -> io::Result<()> {
        assert_eq!(
            render(
                "c",
                "a.c",
                "cc --version",
                "Apple clang version 13.0.0 (x)",
                ""
            )?
            .as_deref(),
            Some("via \x1b[1;38;5;149mC v13.0.0-clang \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn later_command_is_tried() -> io::Result<()> {
        assert_eq!(
            render(
                "c",
                "a.h",
                "gcc --version",
                "gcc (x) 9.3.0\nFree Software Foundation",
                "format = \"$version-$name\""
            )?
            .as_deref(),
            Some("v9.3.0-gcc")
        );
        Ok(())
    }

    #[test]
    fn unknown_compiler_has_no_name() -> io::Result<()> {
        assert_eq!(
            render(
                "c",
                "a.c",
                "cc --version",
                "HISOFT 1.2",
                "format = \"x$version$name\""
            )?
            .as_deref(),
            Some("x")
        );
        Ok(())
    }

    #[test]
    fn cpp_is_shown_only_on_request() -> io::Result<()> {
        let cpp = |config| render("cpp", "a.cpp", "c++ --version", "clang 14.0.1", config);
        assert_eq!(cpp("")?, None);
        assert_eq!(
            cpp("disabled = false")?.as_deref(),
            Some("via \x1b[1;38;5;149mC++ v14.0.1-clang++ \x1b[0m")
        );
        assert_eq!(cpp("disabled = false\nformat = 1")?, None);
        Ok(())
    }

    #[test]
    fn fortran_is_recognised() -> io::Result<()> {
        assert_eq!(
            render(
                "fortran",
                "a.f90",
                "gfortran --version",
                "GNU Fortran (x) 14.1.0",
                ""
            )?
            .as_deref(),
            Some("via \x1b[1;35m\u{1f175}  14.1.0-gfortran \x1b[0m")
        );
        Ok(())
    }
}
