use std::cell::Cell;
use std::path::Path;

use crate::files::read_file;
use crate::toml::{self, Table, Value};

pub struct Config {
    table: Option<Table>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootConfig {
    pub format: String,
    pub right_format: String,
    pub continuation_prompt: String,
    pub scan_timeout: u64,
    pub command_timeout: u64,
    pub add_newline: bool,
    pub follow_symlinks: bool,
    pub palette: Vec<(String, String)>,
}

pub struct Reader<'a, 'f> {
    table: Option<&'a Table>,
    failed: &'f Cell<bool>,
}

fn read_with<'a, T>(table: Option<&'a Table>, read: impl for<'f> Fn(&Reader<'a, 'f>) -> T) -> T {
    let failed = Cell::new(false);
    let value = read(&Reader {
        table,
        failed: &failed,
    });
    if failed.get() {
        read(&Reader {
            table: None,
            failed: &failed,
        })
    } else {
        value
    }
}

fn read_root(reader: &Reader<'_, '_>) -> RootConfig {
    reader.str("$schema", "");
    reader.str_map("profiles");
    let palettes: Vec<(&str, Vec<(String, String)>)> = reader
        .value("palettes")
        .map(|value| {
            let Some(palettes) = value.as_table() else {
                reader.fail();
                return Vec::new();
            };
            let palettes_reader = Reader {
                table: Some(palettes),
                failed: reader.failed,
            };
            palettes
                .iter()
                .map(|(name, _)| {
                    (
                        name.as_str(),
                        palettes_reader
                            .str_map(name)
                            .into_iter()
                            .map(|(name, color)| (name.to_owned(), color.to_owned()))
                            .collect(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let palette = reader.optional_str("palette");
    RootConfig {
        format: reader.str("format", "$all").to_owned(),
        right_format: reader.str("right_format", "").to_owned(),
        continuation_prompt: reader
            .str("continuation_prompt", "[\u{2219}](bright-black) ")
            .to_owned(),
        scan_timeout: reader.u64("scan_timeout", 30),
        command_timeout: reader.u64("command_timeout", 500),
        add_newline: reader.bool("add_newline", true),
        follow_symlinks: reader.bool("follow_symlinks", true),
        palette: palettes
            .into_iter()
            .find(|(name, _)| Some(*name) == palette)
            .map(|(_, colors)| colors)
            .unwrap_or_default(),
    }
}

impl Config {
    pub fn from_file(path: Option<&Path>) -> Self {
        Self {
            table: path
                .and_then(read_file)
                .and_then(|content| toml::parse(&content)),
        }
    }

    pub fn from_table(table: Table) -> Self {
        Self { table: Some(table) }
    }

    pub fn value(&self, name: &str) -> Option<&Value> {
        toml::get(self.table.as_ref()?, name)
    }

    pub fn is_disabled(&self, name: &str) -> bool {
        self.value(name)
            .and_then(|module| module.get("disabled"))
            .and_then(Value::as_bool)
            == Some(true)
    }

    pub fn module<'a, T>(&'a self, name: &str, read: impl for<'f> Fn(&Reader<'a, 'f>) -> T) -> T {
        read_with(self.value(name).and_then(Value::as_table), |reader| {
            reader.bool("disabled", false);
            read(reader)
        })
    }

    pub fn root(&self) -> RootConfig {
        read_with(self.table.as_ref(), read_root)
    }
}

impl<'a, 'f> Reader<'a, 'f> {
    pub fn fail(&self) {
        self.failed.set(true);
    }

    pub fn value(&self, key: &str) -> Option<&'a Value> {
        toml::get(self.table?, key)
    }

    fn typed<T>(&self, key: &str, convert: impl Fn(&'a Value) -> Option<T>) -> Option<T> {
        let converted = convert(self.value(key)?);
        if converted.is_none() {
            self.fail();
        }
        converted
    }

    pub fn str(&self, key: &str, default: &'a str) -> &'a str {
        self.optional_str(key).unwrap_or(default)
    }

    pub fn str_with_alias(&self, key: &str, alias: &str, default: &'a str) -> &'a str {
        let value = self.optional_str(key);
        let aliased = self.optional_str(alias);
        if self.value(key).is_some() && self.value(alias).is_some() {
            self.fail();
        }
        value.or(aliased).unwrap_or(default)
    }

    pub fn optional_str(&self, key: &str) -> Option<&'a str> {
        self.typed(key, Value::as_str)
    }

    pub fn bool(&self, key: &str, default: bool) -> bool {
        self.typed(key, Value::as_bool).unwrap_or(default)
    }

    pub fn i64(&self, key: &str, default: i64) -> i64 {
        self.typed(key, Value::as_integer).unwrap_or(default)
    }

    pub fn usize(&self, key: &str, default: usize) -> usize {
        self.typed(key, |value| value.as_integer()?.try_into().ok())
            .unwrap_or(default)
    }

    pub fn u64(&self, key: &str, default: u64) -> u64 {
        self.typed(key, |value| value.as_integer()?.try_into().ok())
            .unwrap_or(default)
    }

    pub fn optional_u32(&self, key: &str) -> Option<u32> {
        self.typed(key, |value| value.as_integer()?.try_into().ok())
    }

    pub fn strs(&self, key: &str, default: &[&'a str]) -> Vec<&'a str> {
        self.typed(key, strs).unwrap_or_else(|| default.to_vec())
    }

    pub fn strs_or_str(&self, key: &str, default: &[&'a str]) -> Vec<&'a str> {
        self.typed(key, |value| {
            value
                .as_str()
                .map(|text| vec![text])
                .or_else(|| strs(value))
        })
        .unwrap_or_else(|| default.to_vec())
    }

    pub fn str_lists(&self, key: &str, default: &[&[&'a str]]) -> Vec<Vec<&'a str>> {
        self.typed(key, |value| value.as_array()?.iter().map(strs).collect())
            .unwrap_or_else(|| default.iter().map(|list| list.to_vec()).collect())
    }

    pub fn str_map(&self, key: &str) -> Vec<(&'a str, &'a str)> {
        self.typed(key, |value| {
            value
                .as_table()?
                .iter()
                .map(|(name, value)| Some((name.as_str(), value.as_str()?)))
                .collect()
        })
        .unwrap_or_default()
    }

    pub fn tables(&self, key: &str) -> Option<Vec<Reader<'a, 'f>>> {
        self.typed(key, |value| {
            value
                .as_array()?
                .iter()
                .map(|value| {
                    Some(Reader {
                        table: Some(value.as_table()?),
                        failed: self.failed,
                    })
                })
                .collect()
        })
    }

    pub fn has_only(&self, keys: &[&str]) -> bool {
        self.table
            .is_none_or(|table| table.iter().all(|(key, _)| keys.contains(&key.as_str())))
    }
}

fn strs(value: &Value) -> Option<Vec<&str>> {
    value.as_array()?.iter().map(Value::as_str).collect()
}

#[cfg(test)]
mod tests {
    use super::{Config, Reader};
    use crate::files::TempDir;
    use crate::toml;

    fn config(document: &str) -> Config {
        Config::from_table(toml::parse(document).unwrap_or_default())
    }

    fn read<T>(module: &str, read: impl for<'f> Fn(&Reader<'_, 'f>) -> T) -> T {
        config(&format!("[m]\n{module}")).module("m", read)
    }

    #[test]
    fn missing_file_uses_the_defaults() {
        let root = Config::from_file(None).root();
        assert_eq!(root.format, "$all");
        assert_eq!(root.right_format, "");
        assert_eq!(root.continuation_prompt, "[\u{2219}](bright-black) ");
        assert_eq!(root.scan_timeout, 30);
        assert_eq!(root.command_timeout, 500);
        assert!(root.add_newline);
        assert!(root.follow_symlinks);
        assert!(root.palette.is_empty());
    }

    #[test]
    fn file_is_read() -> std::io::Result<()> {
        let dir = TempDir::new()?;
        let path = dir.path().join("starship.toml");
        std::fs::write(&path, "add_newline = false\nscan_timeout = 5")?;
        let root = Config::from_file(Some(&path)).root();
        assert!(!root.add_newline);
        assert_eq!(root.scan_timeout, 5);
        Ok(())
    }

    #[test]
    fn invalid_file_uses_the_defaults() -> std::io::Result<()> {
        let dir = TempDir::new()?;
        let path = dir.path().join("starship.toml");
        std::fs::write(&path, "add_newline = false\n[")?;
        assert!(Config::from_file(Some(&path)).root().add_newline);
        Ok(())
    }

    #[test]
    fn mistyped_root_key_restores_the_defaults() {
        for document in [
            "add_newline = false\nformat = 1",
            "add_newline = false\nscan_timeout = -1",
            "add_newline = false\npalettes = 1",
            "add_newline = false\n[palettes]\na = 1",
            "add_newline = false\n[palettes.a]\nb = 1",
        ] {
            assert!(config(document).root().add_newline, "{document}");
        }
    }

    #[test]
    fn selected_palette_is_read() {
        assert_eq!(
            config("palette = \"b\"\n[palettes.a]\nx = \"red\"\n[palettes.b]\nx = \"blue\"")
                .root()
                .palette,
            [("x".to_owned(), "blue".to_owned())]
        );
    }

    #[test]
    fn missing_palette_is_empty() {
        assert!(
            config("palette = \"b\"\n[palettes.a]\nx = \"red\"")
                .root()
                .palette
                .is_empty()
        );
    }

    #[test]
    fn only_a_true_boolean_disables() {
        assert!(config("[m]\ndisabled = true").is_disabled("m"));
        assert!(!config("[m]\ndisabled = false").is_disabled("m"));
        assert!(!config("[m]\ndisabled = \"true\"").is_disabled("m"));
        assert!(!config("m = true").is_disabled("m"));
        assert!(!config("").is_disabled("m"));
    }

    #[test]
    fn module_without_a_table_uses_the_defaults() {
        assert_eq!(
            config("m = 1").module("m", |reader| reader.str("a", "x")),
            "x"
        );
    }

    #[test]
    fn values_are_read() {
        assert_eq!(
            read("a = \"y\"", |reader| reader.str("a", "x").to_owned()),
            "y"
        );
        assert_eq!(
            read("b = \"y\"", |reader| reader
                .str_with_alias("a", "b", "x")
                .to_owned()),
            "y"
        );
        assert_eq!(read("a = 2", |reader| reader.i64("a", 1)), 2);
        assert_eq!(read("a = 2", |reader| reader.usize("a", 1)), 2);
        assert_eq!(read("a = 2", |reader| reader.u64("a", 1)), 2);
        assert_eq!(read("a = 2", |reader| reader.optional_u32("a")), Some(2));
        assert!(read("a = true", |reader| reader.bool("a", false)));
    }

    #[test]
    fn mistyped_values_use_the_defaults() {
        assert_eq!(read("a = -1", |reader| reader.usize("a", 1)), 1);
        assert_eq!(read("a = -1", |reader| reader.u64("a", 1)), 1);
        assert_eq!(read("a = -1", |reader| reader.optional_u32("a")), None);
        assert_eq!(read("a = 1.5", |reader| reader.i64("a", 1)), 1);
        assert!(read("a = 0", |reader| reader.bool("a", true)));
    }

    #[test]
    fn lists_are_read() {
        assert_eq!(
            read("a = [\"y\", \"z\"]", |reader| reader
                .strs("a", &["x"])
                .join(",")),
            "y,z"
        );
        assert_eq!(
            read("a = \"y\"", |reader| reader
                .strs_or_str("a", &["x"])
                .join(",")),
            "y"
        );
        assert_eq!(
            read("a = [\"y\"]", |reader| reader
                .strs_or_str("a", &["x"])
                .join(",")),
            "y"
        );
        assert_eq!(
            read("a = [[\"y\", \"z\"], []]", |reader| reader
                .str_lists("a", &[&["x"]])
                .len()),
            2
        );
    }

    #[test]
    fn mistyped_lists_use_the_defaults() {
        assert_eq!(
            read("a = [\"y\", 1]", |reader| reader
                .strs("a", &["x"])
                .join(",")),
            "x"
        );
        assert_eq!(
            read("a = 1", |reader| reader.strs_or_str("a", &["x"]).join(",")),
            "x"
        );
        assert_eq!(
            read("a = [\"y\"]", |reader| reader
                .str_lists("a", &[&["x"]])
                .concat()
                .join(",")),
            "x"
        );
    }

    #[test]
    fn maps_keep_their_order() {
        assert_eq!(
            read("a = { z = \"1\", b = \"2\" }", |reader| reader
                .str_map("a")
                .iter()
                .map(|(name, value)| format!("{name}{value}"))
                .collect::<String>()),
            "z1b2"
        );
    }

    #[test]
    fn mistyped_map_is_empty() {
        assert_eq!(read("a = { z = 1 }", |reader| reader.str_map("a").len()), 0);
    }

    #[test]
    fn tables_are_read() {
        assert_eq!(
            read("a = [{ x = 1 }, { x = 2 }]", |reader| reader
                .tables("a")
                .map(|tables| tables
                    .iter()
                    .map(|table| table.i64("x", 0))
                    .sum::<i64>())),
            Some(3)
        );
    }

    #[test]
    fn mistyped_tables_are_missing() {
        assert!(read("a = [1]", |reader| reader.tables("a").is_none()));
        assert!(read("a = [{ x = true }]", |reader| {
            let tables = reader.tables("a");
            tables.iter().flatten().for_each(|table| {
                table.i64("x", 0);
            });
            tables.is_none()
        }));
    }

    #[test]
    fn unexpected_keys_are_noticed() {
        assert!(read("a = 1", |reader| reader.has_only(&["a", "b"])));
        assert!(!read("a = 1\nc = 1", |reader| reader.has_only(&["a", "b"])));
    }
}
