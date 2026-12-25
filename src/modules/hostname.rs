use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::segment::Segment;
use crate::sys;

struct Settings<'a> {
    ssh_only: bool,
    ssh_symbol: &'a str,
    trim_at: &'a str,
    detect_env_vars: Vec<&'a str>,
    format: &'a str,
    style: &'a str,
    aliases: Vec<(&'a str, &'a str)>,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        ssh_only: reader.bool("ssh_only", true),
        ssh_symbol: reader.str("ssh_symbol", "\u{1f310} "),
        trim_at: reader.str("trim_at", "."),
        detect_env_vars: reader.strs("detect_env_vars", &[]),
        format: reader.str("format", "[$ssh_symbol$hostname]($style) in "),
        style: reader.str("style", "green dimmed bold"),
        aliases: reader.str_map("aliases"),
    }
}

fn is_ssh(ctx: &Context) -> bool {
    ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]
        .into_iter()
        .any(|variable| ctx.env_os(variable).is_some())
}

pub fn detect(ctx: &Context) -> Verdict {
    let settings = ctx.config.module("hostname", read);
    if (settings.ssh_only && !is_ssh(ctx)) || !ctx.detect_env_vars(&settings.detect_env_vars) {
        Verdict::Hidden
    } else {
        Verdict::Ready
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("hostname", read);
    let name = sys::hostname()?;
    let host = name
        .split_once(settings.trim_at)
        .filter(|_| !settings.trim_at.is_empty())
        .map_or(name.as_str(), |(host, _)| host);
    let host = settings
        .aliases
        .iter()
        .find(|(name, _)| *name == host)
        .map_or(host, |(_, alias)| alias);
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "hostname" => Some(Value::Text(host.to_owned())),
            "ssh_symbol" if is_ssh(ctx) => Some(format::styled(
                settings.ssh_symbol,
                settings.style,
                ctx.palette(),
                &|variable| (variable == "hostname").then(|| host.to_owned()),
            )),
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use crate::sys;
    use crate::testing::ModuleRenderer;

    fn hostname() -> String {
        sys::hostname().expect("this machine has a name")
    }

    fn render(variables: &[(&str, &str)], config: &str) -> Option<String> {
        variables
            .iter()
            .fold(
                ModuleRenderer::new("hostname"),
                |renderer, (name, value)| renderer.env(name, value),
            )
            .config(&format!("[hostname]\n{config}"))
            .collect()
    }

    #[test]
    fn local_session_is_hidden() {
        assert_eq!(render(&[], ""), None);
    }

    #[test]
    fn ssh_session_shows_the_symbol() {
        for variable in ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"] {
            assert_eq!(
                render(&[(variable, "x")], "trim_at = \"\""),
                Some(format!("\x1b[1;2;32m\u{1f310} {}\x1b[0m in ", hostname())),
                "{variable}"
            );
        }
    }

    #[test]
    fn local_session_is_shown_without_the_symbol_on_request() {
        assert_eq!(
            render(&[], "ssh_only = false\ntrim_at = \"\""),
            Some(format!("\x1b[1;2;32m{}\x1b[0m in ", hostname()))
        );
    }

    #[test]
    fn missing_environment_variable_hides_the_module() {
        let config =
            "ssh_only = false\ntrim_at = \"\"\nformat = \"$hostname\"\ndetect_env_vars = [\"X\"]";
        assert_eq!(render(&[], config), None);
        assert_eq!(render(&[("X", "")], config), Some(hostname()));
    }

    #[test]
    fn name_ends_at_the_separator() {
        let hostname = hostname();
        let (start, _) = hostname.split_at(hostname.len() / 2);
        let (_, separator) = hostname.split_at(start.len());
        assert_eq!(
            render(
                &[],
                &format!("ssh_only = false\ntrim_at = \"{separator}\"\nformat = \"$hostname|\"")
            ),
            Some(format!("{start}|"))
        );
        assert_eq!(
            render(
                &[],
                "ssh_only = false\ntrim_at = \"//\"\nformat = \"$hostname\""
            ),
            Some(hostname.clone())
        );
        assert_eq!(
            render(&[], "ssh_only = false\nformat = \"$hostname\"").as_deref(),
            hostname.split('.').next()
        );
    }

    #[test]
    fn alias_replaces_the_name_without_the_domain() {
        let hostname = hostname();
        let host = hostname.split('.').next().expect("first label");
        assert_eq!(
            render(
                &[("SSH_TTY", "x")],
                &format!(
                    "aliases = {{ \"{host}\" = \"homeworld\" }}\nssh_symbol = \"<$hostname>\"\nformat = \"$ssh_symbol $hostname\""
                )
            )
            .as_deref(),
            Some("<homeworld> homeworld")
        );
    }
}
