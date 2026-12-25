use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::segment::Segment;
use crate::version;

pub struct Language {
    pub name: &'static str,
    pub format: &'static str,
    pub version_format: &'static str,
    pub symbol: &'static str,
    pub style: &'static str,
    pub extensions: &'static [&'static str],
    pub files: &'static [&'static str],
    pub folders: &'static [&'static str],
}

pub struct Settings<'a> {
    pub format: &'a str,
    pub version_format: &'a str,
    pub symbol: &'a str,
    pub style: &'a str,
    pub extensions: Vec<&'a str>,
    pub files: Vec<&'a str>,
    pub folders: Vec<&'a str>,
}

impl Language {
    pub const DEFAULT: Self = Self {
        name: "",
        format: "via [$symbol($version )]($style)",
        version_format: "v${raw}",
        symbol: "",
        style: "",
        extensions: &[],
        files: &[],
        folders: &[],
    };

    pub fn read<'a>(&self, reader: &Reader<'a, '_>) -> Settings<'a> {
        Settings {
            format: reader.str("format", self.format),
            version_format: reader.str("version_format", self.version_format),
            symbol: reader.str("symbol", self.symbol),
            style: reader.str("style", self.style),
            extensions: reader.strs("detect_extensions", self.extensions),
            files: reader.strs("detect_files", self.files),
            folders: reader.strs("detect_folders", self.folders),
        }
    }

    pub fn settings<'a>(&self, ctx: &'a Context) -> Settings<'a> {
        ctx.config.module(self.name, |reader| self.read(reader))
    }

    pub fn detect(&self, ctx: &Context) -> Verdict {
        self.settings(ctx).detect(ctx)
    }
}

impl<'a> Settings<'a> {
    pub fn matches(&self, ctx: &Context) -> Option<bool> {
        ctx.dir_matches(&self.files, &self.extensions, &self.folders)
    }

    pub fn detect(&self, ctx: &Context) -> Verdict {
        if self.matches(ctx) == Some(true) {
            Verdict::NeedsCommand
        } else {
            Verdict::Hidden
        }
    }

    pub fn version(&self, version: &str) -> Option<Value> {
        version::format_module_version(version, self.version_format).map(Value::Text)
    }

    pub fn render(
        &self,
        ctx: &Context,
        values: &dyn Fn(&str) -> Option<Value>,
    ) -> Option<Vec<Segment>> {
        self.render_styled(ctx, &|| self.style, values)
    }

    pub fn render_styled(
        &self,
        ctx: &Context,
        style: &dyn Fn() -> &'a str,
        values: &dyn Fn(&str) -> Option<Value>,
    ) -> Option<Vec<Segment>> {
        format::render(
            self.format,
            ctx.palette(),
            &|variable| match variable {
                "symbol" => Some(Value::Format(self.symbol.to_owned())),
                _ => values(variable),
            },
            &|variable| (variable == "style").then(|| style().to_owned()),
        )
    }
}

pub fn word(text: &str, index: usize) -> Option<String> {
    text.split_whitespace().nth(index).map(str::to_owned)
}
