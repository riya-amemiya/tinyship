use std::path::Path;

use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::format::Value;
use crate::ini;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings as LanguageSettings, word};
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "python",
    format: "via [${symbol}${pyenv_prefix}(${version} )(\\($virtualenv\\) )]($style)",
    symbol: "\u{1f40d} ",
    style: "yellow bold",
    extensions: &["py", "ipynb"],
    files: &[
        "requirements.txt",
        ".python-version",
        "pyproject.toml",
        "Pipfile",
        "tox.ini",
        "setup.py",
        "__init__.py",
    ],
    ..Language::DEFAULT
};

struct Settings<'a> {
    language: LanguageSettings<'a>,
    pyenv_version_name: bool,
    pyenv_prefix: &'a str,
    binaries: Vec<Vec<&'a str>>,
    env_vars: Vec<&'a str>,
    generic_venv_names: Vec<&'a str>,
}

fn read_binaries<'a>(reader: &Reader<'a, '_>) -> Vec<Vec<&'a str>> {
    let Some(value) = reader.value("python_binary") else {
        return vec![vec!["python"], vec!["python3"], vec!["python2"]];
    };
    if let Some(binary) = value.as_str() {
        return vec![vec![binary]];
    }
    value
        .as_array()
        .and_then(|binaries| {
            binaries
                .iter()
                .map(|binary| {
                    binary.as_str().map(|name| vec![name]).or_else(|| {
                        binary
                            .as_array()?
                            .iter()
                            .map(|argument| argument.as_str())
                            .collect()
                    })
                })
                .collect()
        })
        .unwrap_or_else(|| {
            reader.fail();
            Vec::new()
        })
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        language: LANGUAGE.read(reader),
        pyenv_version_name: reader.bool("pyenv_version_name", false),
        pyenv_prefix: reader.str("pyenv_prefix", "pyenv "),
        binaries: read_binaries(reader),
        env_vars: reader.strs("detect_env_vars", &["VIRTUAL_ENV"]),
        generic_venv_names: reader.strs("generic_venv_names", &[]),
    }
}

fn version(ctx: &Context, settings: &Settings) -> Option<Value> {
    if settings.pyenv_version_name {
        return ctx
            .env("PYENV_VERSION")
            .or_else(|| {
                Some(
                    ctx.exec("pyenv", &["version-name"])?
                        .stdout
                        .trim()
                        .to_owned(),
                )
            })
            .map(Value::Text);
    }
    let output = settings.binaries.iter().find_map(|binary| {
        let (program, arguments) = binary.split_first()?;
        ctx.exec(program, &[arguments, &["--version"]].concat())
    })?;
    settings.language.version(&word(&output.into_text(), 1)?)
}

fn virtual_environment(ctx: &Context, generic_names: &[&str]) -> Option<String> {
    let path = ctx.env("VIRTUAL_ENV")?;
    let path = Path::new(&path);
    let name = |path: &Path| Some(path.file_name()?.to_str()?.to_owned());
    let prompt = || {
        ini::parse_without_escapes(&read_file(&path.join("pyvenv.cfg"))?)?
            .get(None, "prompt")
            .map(|prompt| prompt.trim_matches(['(', ')']).to_owned())
    };
    let environment = prompt().or_else(|| name(path))?;
    if generic_names.contains(&environment.as_str()) {
        name(path.parent()?)
    } else {
        Some(environment)
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    let settings = ctx.config.module(LANGUAGE.name, read);
    let has_env_vars = !settings.env_vars.is_empty() && ctx.detect_env_vars(&settings.env_vars);
    match settings.language.matches(ctx) {
        Some(is_match) if is_match || has_env_vars => Verdict::NeedsCommand,
        _ => Verdict::Hidden,
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module(LANGUAGE.name, read);
    settings.language.render(ctx, &|variable| match variable {
        "version" => version(ctx, &settings),
        "virtualenv" => virtual_environment(ctx, &settings.generic_venv_names)
            .map(|name| Value::Text(name.trim().to_owned())),
        "pyenv_prefix" => Some(Value::Text(
            if settings.pyenv_version_name {
                settings.pyenv_prefix
            } else {
                ""
            }
            .to_owned(),
        )),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn stdout(text: &str) -> Option<Output> {
        Some(Output {
            stdout: text.to_owned(),
            stderr: String::new(),
        })
    }

    fn project() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("main.py"))?;
        Ok(dir)
    }

    fn version(config: &str) -> io::Result<Option<String>> {
        let dir = project()?;
        Ok(ModuleRenderer::new("python")
            .path(dir.path())
            .cmd("python3 --version", stdout("Python 3.8.0\n"))
            .cmd(
                "python2 --version",
                Some(Output {
                    stdout: String::new(),
                    stderr: "Python 2.7.17\n".to_owned(),
                }),
            )
            .cmd("uv run python --version", stdout("Python 3.12.1"))
            .cmd("pyenv version-name", stdout("system\n"))
            .config(&format!("[python]\n{config}"))
            .collect())
    }

    #[test]
    fn first_available_binary_is_used() -> io::Result<()> {
        assert_eq!(
            version("")?.as_deref(),
            Some("via \x1b[1;33m\u{1f40d} v3.8.0 \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn binaries_are_configurable() -> io::Result<()> {
        for (binary, expected) in [
            ("\"python2\"", "v2.7.17"),
            ("[\"missing\", \"python3\"]", "v3.8.0"),
            ("[[\"uv\", \"run\", \"python\"]]", "v3.12.1"),
        ] {
            assert_eq!(
                version(&format!("format = \"$version\"\npython_binary = {binary}"))?.as_deref(),
                Some(expected)
            );
        }
        assert_eq!(
            version("format = \"$version\"\npython_binary = 1")?.as_deref(),
            Some("via \x1b[1;33m\u{1f40d} v3.8.0 \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn pyenv_name_replaces_the_version() -> io::Result<()> {
        assert_eq!(
            version("pyenv_version_name = true")?.as_deref(),
            Some("via \x1b[1;33m\u{1f40d} pyenv system \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn virtual_environment_is_shown() -> io::Result<()> {
        let dir = TempDir::new()?;
        let environment = dir.path().join("project/.venv");
        fs::create_dir_all(&environment)?;
        let render = |config: &str| {
            ModuleRenderer::new("python")
                .path(dir.path())
                .env("VIRTUAL_ENV", &environment.to_string_lossy())
                .config(&format!("[python]\nformat = \"$virtualenv\"\n{config}"))
                .collect()
        };
        assert_eq!(render("").as_deref(), Some(".venv"));
        assert_eq!(
            render("generic_venv_names = [\".venv\"]").as_deref(),
            Some("project")
        );
        fs::write(
            environment.join("pyvenv.cfg"),
            "home = x\nprompt = '(foo)'\n",
        )?;
        assert_eq!(render("").as_deref(), Some("foo"));
        assert_eq!(render("detect_env_vars = []"), None);
        Ok(())
    }
}
