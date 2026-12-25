use std::thread;

use crate::context::{Context, Shell, Target};
use crate::escape::wrap_control_sequences;
use crate::format::{self, Value};
use crate::modules::{self, Module, Verdict};
use crate::paint::paint;
use crate::segment::Segment;

type Rendered = Vec<(&'static str, Vec<Segment>)>;

fn selected_modules(ctx: &Context, variables: &[&str]) -> Vec<&'static Module> {
    let right = format::parse(&ctx.root.right_format)
        .map(|format| format.variables())
        .unwrap_or_default();
    modules::ALL
        .iter()
        .filter(|module| {
            variables.contains(&module.name)
                || (variables.contains(&"all") && !right.contains(&module.name))
        })
        .filter(|module| !ctx.config.is_disabled(module.name))
        .collect()
}

fn render_modules(ctx: &Context, modules: Vec<&'static Module>) -> Rendered {
    let verdicts: Vec<(&'static Module, Verdict)> = modules
        .into_iter()
        .map(|module| (module, (module.detect)(ctx)))
        .filter(|(_, verdict)| *verdict != Verdict::Hidden)
        .collect();
    let render = |module: &'static Module| (module.name, (module.render)(ctx).unwrap_or_default());
    let commands = verdicts
        .iter()
        .filter(|(_, verdict)| *verdict == Verdict::NeedsCommand)
        .count();
    if commands < 2 {
        return verdicts
            .into_iter()
            .map(|(module, _)| render(module))
            .collect();
    }
    thread::scope(|scope| {
        let (threaded, direct): (Vec<_>, Vec<_>) = verdicts
            .into_iter()
            .partition(|(_, verdict)| *verdict == Verdict::NeedsCommand);
        let handles: Vec<_> = threaded
            .into_iter()
            .map(|(module, _)| scope.spawn(move || render(module)))
            .collect();
        let mut rendered: Rendered = direct
            .into_iter()
            .map(|(module, _)| render(module))
            .collect();
        rendered.extend(handles.into_iter().filter_map(|handle| handle.join().ok()));
        rendered
    })
}

fn render_main(ctx: &Context) -> Option<Vec<Segment>> {
    let format = format::parse(&ctx.root.format)?;
    let variables = format.variables();
    let rendered = render_modules(ctx, selected_modules(ctx, &variables));
    let segments = |name: &str| {
        rendered
            .iter()
            .find(|(module, _)| *module == name)
            .map(|(_, segments)| segments.clone())
    };
    format.render(
        ctx.palette(),
        &|variable| {
            if variable != "all" {
                return segments(variable).map(Value::Segments);
            }
            Some(Value::Segments(
                modules::ALL
                    .iter()
                    .filter(|module| !variables.contains(&module.name))
                    .filter_map(|module| segments(module.name))
                    .flatten()
                    .collect(),
            ))
        },
        &|_| None,
    )
}

pub fn render(ctx: &Context) -> String {
    if ctx.env("TERM").as_deref() == Some("dumb") {
        return "tinyship disabled due to TERM=dumb > ".to_owned();
    }
    let segments = match ctx.target {
        Target::Main => render_main(ctx),
        Target::Continuation => format::render(
            &ctx.root.continuation_prompt,
            ctx.palette(),
            &|_| None,
            &|_| None,
        ),
    };
    let mut prompt = String::new();
    if ctx.target == Target::Main {
        if ctx.shell == Shell::Fish {
            prompt.push_str("\x1b[J");
        }
        if ctx.root.add_newline {
            prompt.push('\n');
        }
    }
    prompt
        .push_str(&segments.map_or_else(|| ">".to_owned(), |segments| paint(&segments, ctx.shell)));
    wrap_control_sequences(prompt, ctx.shell)
}

#[cfg(test)]
mod tests {
    use super::render;
    use crate::config::Config;
    use crate::context::{Context, Env, Setup, Shell, Target};
    use crate::testing::setup;
    use crate::toml;

    fn prompt(document: &str, change: impl FnOnce(Setup) -> Setup) -> String {
        render(&Context::with(change(Setup {
            config: Config::from_table(toml::parse(document).unwrap_or_default()),
            ..setup()
        })))
    }

    #[test]
    fn dumb_terminal_has_a_fixed_prompt() {
        assert_eq!(
            prompt("", |setup| Setup {
                env: Env::Fixed(vec![("TERM".to_owned(), "dumb".to_owned())]),
                ..setup
            }),
            "tinyship disabled due to TERM=dumb > "
        );
    }

    #[test]
    fn newline_precedes_the_modules() {
        assert_eq!(
            prompt("format = \"$character\"", |setup| setup),
            "\n\x1b[1;32m\u{276f}\x1b[0m "
        );
        assert_eq!(
            prompt("format = \"x\"\nadd_newline = false", |setup| setup),
            "x"
        );
    }

    #[test]
    fn fish_clears_the_screen_below() {
        assert_eq!(
            prompt("format = \"x\"", |setup| Setup {
                shell: Shell::Fish,
                ..setup
            }),
            "\x1b[J\nx"
        );
    }

    #[test]
    fn invalid_format_shows_a_plain_sign() {
        assert_eq!(prompt("format = \"[\"", |setup| setup), "\n>");
    }

    #[test]
    fn all_skips_modules_named_elsewhere() {
        assert_eq!(
            prompt(
                "format = \"$jobs$all\"\nright_format = \"$character$directory\"",
                |setup| setup
            ),
            "\n\n"
        );
    }

    #[test]
    fn disabled_module_is_hidden() {
        assert_eq!(
            prompt(
                "format = \"$character(x$character)\"\n[character]\ndisabled = true",
                |setup| { setup }
            ),
            "\n"
        );
    }

    #[test]
    fn continuation_has_its_own_format() {
        let continuation = |setup| Setup {
            target: Target::Continuation,
            shell: Shell::Fish,
            ..setup
        };
        assert_eq!(prompt("", continuation), "\x1b[90m\u{2219}\x1b[0m ");
        assert_eq!(prompt("continuation_prompt = \"[\"", continuation), ">");
    }
}
