use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::format::{self, Value};
use crate::ini::{self, Ini};
use crate::modules::Verdict;
use crate::modules::cmd_duration::duration;
use crate::modules::gcloud::alias;
use crate::segment::Segment;
use crate::sha1::hex_digest;
use crate::timestamp;

struct Settings<'a> {
    format: &'a str,
    symbol: &'a str,
    style: &'a str,
    region_aliases: Vec<(&'a str, &'a str)>,
    profile_aliases: Vec<(&'a str, &'a str)>,
    expiration_symbol: &'a str,
    force_display: bool,
}

struct Files {
    config: Option<Ini>,
    credentials: Option<Ini>,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        format: reader.str(
            "format",
            "on [$symbol($profile )(\\($region\\) )(\\[$duration\\] )]($style)",
        ),
        symbol: reader.str("symbol", "\u{2601}\u{fe0f}  "),
        style: reader.str("style", "bold yellow"),
        region_aliases: reader.str_map("region_aliases"),
        profile_aliases: reader.str_map("profile_aliases"),
        expiration_symbol: reader.str("expiration_symbol", "X"),
        force_display: reader.bool("force_display", false),
    }
}

fn first_env(ctx: &Context, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| ctx.env(name))
}

fn load(ctx: &Context, variables: &[&str], name: &str) -> Option<Ini> {
    let path = first_env(ctx, variables)
        .map(PathBuf::from)
        .or_else(|| Some(ctx.home()?.join(".aws").join(name)))?;
    ini::parse(&read_file(&path)?)
}

fn config_section(profile: Option<&str>) -> String {
    profile.map_or_else(
        || "default".to_owned(),
        |profile| format!("profile {profile}"),
    )
}

impl Files {
    fn config(&self, profile: Option<&str>, keys: &[&str]) -> Option<&str> {
        let section = config_section(profile);
        keys.iter()
            .find_map(|key| self.config.as_ref()?.get(Some(&section), key))
    }

    fn credentials(&self, profile: Option<&str>, keys: &[&str]) -> Option<&str> {
        keys.iter().find_map(|key| {
            self.credentials
                .as_ref()?
                .get(Some(profile.unwrap_or("default")), key)
        })
    }

    fn has_process_or_sso(&self, profile: Option<&str>) -> bool {
        self.config.is_some()
            && (self
                .config(
                    profile,
                    &["credential_process", "sso_session", "sso_start_url"],
                )
                .is_some()
                || self
                    .credentials(profile, &["credential_process", "sso_start_url"])
                    .is_some())
    }

    fn has_credentials(&self, ctx: &Context, profile: Option<&str>) -> bool {
        first_env(
            ctx,
            &[
                "AWS_ACCESS_KEY_ID",
                "AWS_SECRET_ACCESS_KEY",
                "AWS_SESSION_TOKEN",
                "AWS_CONTAINER_CREDENTIALS_FULL_URI",
                "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
            ],
        )
        .is_some()
            || self.credentials(profile, &["aws_access_key_id"]).is_some()
    }

    fn has_source_credentials(&self, ctx: &Context, profile: Option<&str>) -> bool {
        let source = self.config(profile, &["source_profile"]);
        self.config
            .as_ref()
            .is_some_and(|config| config.has_section(&config_section(profile)))
            && (self.has_process_or_sso(source) || self.has_credentials(ctx, source))
    }

    fn expiration(&self, ctx: &Context, profile: Option<&str>) -> Option<i64> {
        if let Some(expiration) = first_env(
            ctx,
            &[
                "AWS_CREDENTIAL_EXPIRATION",
                "AWS_SESSION_EXPIRATION",
                "AWSUME_EXPIRATION",
            ],
        ) {
            return timestamp::parse(&expiration);
        }
        if self
            .credentials
            .as_ref()
            .is_some_and(|credentials| credentials.has_section(profile.unwrap_or("default")))
        {
            return timestamp::parse(
                self.credentials(profile, &["expiration", "x_security_token_expires"])?,
            );
        }
        let session = self.config(profile, &["sso_session", "sso_start_url"])?;
        let cache = ctx
            .home()?
            .join(".aws/sso/cache")
            .join(format!("{}.json", hex_digest(session.as_bytes())));
        timestamp::parse(
            ninjson::parse(&read_file(&cache)?)
                .ok()?
                .get("expiresAt")?
                .as_str()?,
        )
    }
}

fn remaining(seconds: i64, expired: &str) -> String {
    match u128::try_from(seconds) {
        Ok(seconds) if seconds > 0 => duration(seconds * 1000, false),
        _ => expired.to_owned(),
    }
}

pub fn detect(_ctx: &Context) -> Verdict {
    Verdict::Ready
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("aws", read);
    let mut files = Files {
        config: load(ctx, &["AWS_CONFIG_FILE"], "config"),
        credentials: None,
    };
    let profile = first_env(
        ctx,
        &[
            "AWSU_PROFILE",
            "AWS_VAULT",
            "AWSUME_PROFILE",
            "AWS_PROFILE",
            "AWS_SSO_PROFILE",
        ],
    );
    let region = first_env(ctx, &["AWS_REGION", "AWS_DEFAULT_REGION"]).or_else(|| {
        files
            .config(profile.as_deref(), &["region"])
            .map(str::to_owned)
    });
    if profile.is_none() && region.is_none() {
        return None;
    }
    files.credentials = load(
        ctx,
        &["AWS_SHARED_CREDENTIALS_FILE", "AWS_CREDENTIALS_FILE"],
        "credentials",
    );
    if !settings.force_display
        && !files.has_process_or_sso(profile.as_deref())
        && !files.has_source_credentials(ctx, profile.as_deref())
        && !files.has_credentials(ctx, profile.as_deref())
    {
        return None;
    }
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "profile" => Some(alias(profile.clone()?, &settings.profile_aliases)),
            "region" => Some(alias(region.clone()?, &settings.region_aliases)),
            "duration" => {
                let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
                Some(Value::Text(remaining(
                    files.expiration(ctx, profile.as_deref())? - i64::try_from(now).ok()?,
                    settings.expiration_symbol,
                )))
            }
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use super::remaining;
    use crate::sha1::hex_digest;
    use crate::testing::{ModuleRenderer, TempDir};

    const PAST: &str = "2020-01-01T00:00:00Z";
    const NAMES: &str = "[aws]\nforce_display = true\nformat = \"$profile,$region\"";
    const DURATION: &str = "[aws]\nforce_display = true\nformat = \"$region$duration\"";

    fn renderer(config: &str, credentials: &str) -> io::Result<(TempDir, ModuleRenderer)> {
        let dir = TempDir::new()?;
        fs::create_dir_all(dir.path().join(".aws/sso/cache"))?;
        fs::write(dir.path().join(".aws/config"), config)?;
        fs::write(dir.path().join(".aws/credentials"), credentials)?;
        let renderer = ModuleRenderer::new("aws").home(dir.path());
        Ok((dir, renderer))
    }

    fn write_cache(dir: &TempDir, session: &str, document: &str) -> io::Result<()> {
        fs::write(
            dir.path()
                .join(".aws/sso/cache")
                .join(format!("{}.json", hex_digest(session.as_bytes()))),
            document,
        )
    }

    #[test]
    fn missing_profile_and_region_are_hidden() -> io::Result<()> {
        let force = "[aws]\nforce_display = true";
        let credentials = "[default]\naws_access_key_id = x";
        assert_eq!(ModuleRenderer::new("aws").config(force).collect(), None);
        assert_eq!(
            ModuleRenderer::new("aws")
                .home(TempDir::new()?.path())
                .config(force)
                .collect(),
            None
        );
        let (_dir, renderer) = renderer("[default]\noutput = json", credentials)?;
        assert_eq!(renderer.config(force).collect(), None);
        Ok(())
    }

    #[test]
    fn names_without_credentials_are_hidden() {
        for variable in ["AWS_PROFILE", "AWS_REGION"] {
            assert_eq!(
                ModuleRenderer::new("aws").env(variable, "x").collect(),
                None,
                "{variable}"
            );
        }
    }

    #[test]
    fn credential_variable_shows_the_module() {
        for variable in [
            "AWS_ACCESS_KEY_ID",
            "AWS_SECRET_ACCESS_KEY",
            "AWS_SESSION_TOKEN",
            "AWS_CONTAINER_CREDENTIALS_FULL_URI",
            "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
        ] {
            assert_eq!(
                ModuleRenderer::new("aws")
                    .env("AWS_PROFILE", "astronauts")
                    .env("AWS_REGION", "ap-northeast-2")
                    .env(variable, "x")
                    .collect()
                    .as_deref(),
                Some("on \x1b[1;33m\u{2601}\u{fe0f}  astronauts (ap-northeast-2) \x1b[0m"),
                "{variable}"
            );
        }
    }

    #[test]
    fn first_profile_variable_wins() {
        let names = [
            "AWSU_PROFILE",
            "AWS_VAULT",
            "AWSUME_PROFILE",
            "AWS_PROFILE",
            "AWS_SSO_PROFILE",
        ];
        for (index, name) in names.iter().enumerate() {
            assert_eq!(
                names[index..]
                    .iter()
                    .rev()
                    .fold(ModuleRenderer::new("aws"), |renderer, name| {
                        renderer.env(name, &name.to_lowercase())
                    })
                    .config(NAMES)
                    .collect(),
                Some(format!("{},", name.to_lowercase()))
            );
        }
    }

    #[test]
    fn first_region_variable_wins() {
        let default = || ModuleRenderer::new("aws").env("AWS_DEFAULT_REGION", "us-east-1");
        assert_eq!(
            default().config(NAMES).collect().as_deref(),
            Some(",us-east-1")
        );
        assert_eq!(
            default()
                .env("AWS_REGION", "ap-northeast-2")
                .config(NAMES)
                .collect()
                .as_deref(),
            Some(",ap-northeast-2")
        );
    }

    #[test]
    fn region_is_read_from_the_section_of_the_profile() -> io::Result<()> {
        let config = "[default]\nregion = us-east-1\n\n[profile a]\nregion = us-east-2\n";
        for (variables, expected) in [
            (vec![], ",us-east-1"),
            (vec![("AWS_PROFILE", "a")], "a,us-east-2"),
            (vec![("AWS_PROFILE", "b")], "b,"),
            (vec![("AWS_PROFILE", "default")], "default,"),
            (
                vec![("AWS_PROFILE", "a"), ("AWS_REGION", "us-west-1")],
                "a,us-west-1",
            ),
        ] {
            let (_dir, renderer) = renderer(config, "")?;
            assert_eq!(
                variables
                    .iter()
                    .fold(renderer, |renderer, (name, value)| renderer
                        .env(name, value))
                    .config(NAMES)
                    .collect()
                    .as_deref(),
                Some(expected),
                "{variables:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn aliases_replace_names() {
        assert_eq!(
            ModuleRenderer::new("aws")
                .env("AWS_PROFILE", "a")
                .env("AWS_REGION", "ap-southeast-2")
                .config(&format!(
                    "{NAMES}\nregion_aliases = {{ ap-southeast-2 = \"au\" }}\nprofile_aliases = {{ a = \"b\" }}"
                ))
                .collect()
                .as_deref(),
            Some("b,au")
        );
    }

    #[test]
    fn default_profile_needs_credentials() -> io::Result<()> {
        let region = "[default]\nregion = r\n";
        for (config, credentials, is_shown) in [
            ("credential_process = x", "", true),
            ("sso_session = x", "", true),
            ("sso_start_url = x", "", true),
            ("", "[default]\ncredential_process = x", true),
            ("", "[default]\nsso_start_url = x", true),
            ("", "[default]\naws_access_key_id = x", true),
            ("", "[default]\naws_secret_access_key = x", false),
            ("", "[default]\nsso_session = x", false),
            ("", "[other]\naws_access_key_id = x", false),
            ("aws_access_key_id = x", "", false),
            ("", "", false),
        ] {
            let (_dir, renderer) = renderer(&format!("{region}{config}"), credentials)?;
            assert_eq!(
                renderer.collect().as_deref(),
                is_shown.then_some("on \x1b[1;33m\u{2601}\u{fe0f}  (r) \x1b[0m"),
                "{config:?} {credentials:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn named_profile_needs_credentials() -> io::Result<()> {
        for (config, credentials, is_shown) in [
            ("[profile a]\ncredential_process = x", "", true),
            ("[profile b]\ncredential_process = x", "", false),
            ("", "[a]\ncredential_process = x", true),
            ("", "[a]\naws_access_key_id = x", true),
            ("", "[profile a]\naws_access_key_id = x", false),
            ("", "[default]\naws_access_key_id = x", false),
            (
                "[profile a]\nsource_profile = b\n[profile b]\nsso_session = x",
                "",
                true,
            ),
            (
                "[profile a]\nsource_profile = b",
                "[b]\naws_access_key_id = x",
                true,
            ),
            (
                "[profile a]\nsource_profile = b",
                "[default]\naws_access_key_id = x",
                false,
            ),
            (
                "[profile a]\noutput = json",
                "[default]\naws_access_key_id = x",
                true,
            ),
        ] {
            let (_dir, renderer) = renderer(config, credentials)?;
            assert_eq!(
                renderer.env("AWS_PROFILE", "a").collect().as_deref(),
                is_shown.then_some("on \x1b[1;33m\u{2601}\u{fe0f}  a \x1b[0m"),
                "{config:?} {credentials:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn credential_process_needs_the_configuration_file() -> io::Result<()> {
        let (dir, renderer) = renderer("", "[a]\ncredential_process = x")?;
        fs::remove_file(dir.path().join(".aws/config"))?;
        assert_eq!(renderer.env("AWS_PROFILE", "a").collect(), None);
        Ok(())
    }

    #[test]
    fn file_locations_come_from_the_environment() -> io::Result<()> {
        let dir = TempDir::new()?;
        let config = dir.path().join("config");
        let credentials = dir.path().join("credentials");
        fs::write(&config, "[default]\nregion = r")?;
        fs::write(&credentials, "[default]\naws_access_key_id = x")?;
        for variable in ["AWS_SHARED_CREDENTIALS_FILE", "AWS_CREDENTIALS_FILE"] {
            assert_eq!(
                ModuleRenderer::new("aws")
                    .env("AWS_CONFIG_FILE", &config.to_string_lossy())
                    .env(variable, &credentials.to_string_lossy())
                    .config("[aws]\nformat = \"$region\"")
                    .collect()
                    .as_deref(),
                Some("r"),
                "{variable}"
            );
        }
        Ok(())
    }

    #[test]
    fn first_expiration_variable_is_used_even_when_invalid() {
        let names = [
            "AWS_CREDENTIAL_EXPIRATION",
            "AWS_SESSION_EXPIRATION",
            "AWSUME_EXPIRATION",
        ];
        for index in 0..names.len() {
            for (first, rest, expected) in [(PAST, "x", "r X"), ("x", PAST, "r")] {
                assert_eq!(
                    names[index + 1..]
                        .iter()
                        .fold(ModuleRenderer::new("aws"), |renderer, name| {
                            renderer.env(name, rest)
                        })
                        .env(names[index], first)
                        .env("AWS_REGION", "r")
                        .config("[aws]\nforce_display = true\nformat = \"$region( $duration)\"")
                        .collect()
                        .as_deref(),
                    Some(expected),
                    "{} {first}",
                    names[index]
                );
            }
        }
    }

    #[test]
    fn expiration_is_read_from_the_credentials_file() -> io::Result<()> {
        for (config, credentials, expected) in [
            ("", format!("[default]\nexpiration = {PAST}"), "rX"),
            (
                "",
                format!("[default]\nx_security_token_expires = {PAST}"),
                "rX",
            ),
            (
                "",
                format!("[default]\nexpiration = x\nx_security_token_expires = {PAST}"),
                "r",
            ),
            ("", format!("[other]\nexpiration = {PAST}"), "r"),
            ("sso_session = s", "[default]\nx = 1".to_owned(), "r"),
            ("sso_session = s", "[other]\nx = 1".to_owned(), "rX"),
        ] {
            let (dir, renderer) =
                renderer(&format!("[default]\nregion = r\n{config}"), &credentials)?;
            write_cache(&dir, "s", &format!("{{\"expiresAt\": \"{PAST}\"}}"))?;
            assert_eq!(
                renderer.config(DURATION).collect().as_deref(),
                Some(expected),
                "{config:?} {credentials:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn expiration_is_read_from_the_sso_cache() -> io::Result<()> {
        for (config, session, document, expected) in [
            ("sso_session = s", "s", "{\"expiresAt\": \"PAST\"}", "rX"),
            ("sso_start_url = u", "u", "{\"expiresAt\": \"PAST\"}", "rX"),
            (
                "sso_start_url = u\nsso_session = s",
                "s",
                "{\"expiresAt\": \"PAST\"}",
                "rX",
            ),
            (
                "sso_start_url = u\nsso_session = s",
                "u",
                "{\"expiresAt\": \"PAST\"}",
                "r",
            ),
            ("sso_session = s", "s", "{\"expiresAt\": 1}", "r"),
            ("sso_session = s", "s", "{\"expiresAt\": \"x\"}", "r"),
            ("sso_session = s", "s", "{}", "r"),
            ("sso_session = s", "s", "{", "r"),
            ("", "s", "{\"expiresAt\": \"PAST\"}", "r"),
        ] {
            let (dir, renderer) = renderer(&format!("[default]\nregion = r\n{config}"), "")?;
            write_cache(&dir, session, &document.replace("PAST", PAST))?;
            assert_eq!(
                renderer.config(DURATION).collect().as_deref(),
                Some(expected),
                "{config:?} {session} {document}"
            );
        }
        Ok(())
    }

    #[test]
    fn remaining_time_is_shown_until_the_credentials_expire() {
        let render = |expiration: &str, config: &str| {
            ModuleRenderer::new("aws")
                .env("AWS_REGION", "r")
                .env("AWS_ACCESS_KEY_ID", "x")
                .env("AWS_SESSION_EXPIRATION", expiration)
                .config(config)
                .collect()
                .expect("visible module")
        };
        assert_eq!(
            render(PAST, "[aws]\nexpiration_symbol = \"!\""),
            "on \x1b[1;33m\u{2601}\u{fe0f}  (r) [!] \x1b[0m"
        );
        let duration = render("9999-01-01T00:00:00Z", "[aws]\nformat = \"$duration\"");
        assert!(
            duration.contains('d') && duration.ends_with('s'),
            "{duration}"
        );
        assert_eq!(remaining(3_723, "X"), "1h2m3s");
        assert_eq!(remaining(1, "X"), "1s");
        assert_eq!(remaining(0, "X"), "X");
        assert_eq!(remaining(-1, "X"), "X");
    }
}
