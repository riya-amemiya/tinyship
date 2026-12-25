const PROGRAM_LIMIT: usize = 100_000;
const DEPTH_LIMIT: usize = 200;

pub struct Regex {
    program: Vec<Instruction>,
    group_names: Vec<Option<String>>,
}

pub struct Captures<'r, 't> {
    regex: &'r Regex,
    text: &'t str,
    spans: Vec<Option<(usize, usize)>>,
}

#[derive(Clone)]
enum Instruction {
    Character(Class),
    Split(usize, usize),
    Jump(usize),
    Save(usize),
    Assert(Assertion),
    Match,
}

#[derive(Clone)]
struct Class {
    items: Vec<Item>,
    is_negated: bool,
    ignores_case: bool,
}

#[derive(Clone)]
enum Item {
    Range(char, char),
    Digit(bool),
    Space(bool),
    Word(bool),
    Nested(Class),
}

#[derive(Clone, Copy)]
enum Assertion {
    Start,
    End,
    LineStart,
    LineEnd,
    WordBoundary,
    NotWordBoundary,
}

#[derive(Clone, Copy, Default)]
struct Flags {
    ignores_case: bool,
    is_multi_line: bool,
    dot_matches_newline: bool,
    is_ungreedy: bool,
}

enum Node {
    Empty,
    Character(Class),
    Assert(Assertion),
    Group(usize, Box<Node>),
    Concat(Vec<Node>),
    Alternate(Vec<Node>),
    Repeat {
        node: Box<Node>,
        minimum: usize,
        maximum: Option<usize>,
        is_greedy: bool,
    },
}

struct Parser<'a> {
    rest: &'a str,
    flags: Flags,
    group_names: Vec<Option<String>>,
    depth: usize,
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

impl Class {
    fn single(items: Vec<Item>, flags: Flags) -> Self {
        Self {
            items,
            is_negated: false,
            ignores_case: flags.ignores_case,
        }
    }

    fn contains(&self, character: char) -> bool {
        let has = |character: char| {
            self.items.iter().any(|item| match item {
                Item::Range(first, last) => (*first..=*last).contains(&character),
                Item::Digit(expected) => character.is_ascii_digit() == *expected,
                Item::Space(expected) => character.is_whitespace() == *expected,
                Item::Word(expected) => is_word(character) == *expected,
                Item::Nested(class) => class.contains(character),
            })
        };
        (has(character)
            || (self.ignores_case
                && (character.to_lowercase().any(has) || character.to_uppercase().any(has))))
            != self.is_negated
    }
}

impl Parser<'_> {
    fn next(&mut self) -> Option<char> {
        let character = self.rest.chars().next()?;
        self.rest = &self.rest[character.len_utf8()..];
        Some(character)
    }

    fn accept(&mut self, expected: &str) -> bool {
        self.rest
            .strip_prefix(expected)
            .map(|rest| self.rest = rest)
            .is_some()
    }

    fn alternation(&mut self) -> Option<Node> {
        self.depth += 1;
        if self.depth > DEPTH_LIMIT {
            return None;
        }
        let flags = self.flags;
        let mut branches = vec![self.concatenation()?];
        while self.accept("|") {
            branches.push(self.concatenation()?);
        }
        self.flags = flags;
        self.depth -= 1;
        Some(if branches.len() == 1 {
            branches.remove(0)
        } else {
            Node::Alternate(branches)
        })
    }

    fn concatenation(&mut self) -> Option<Node> {
        let mut nodes = Vec::new();
        while !self.rest.is_empty() && !self.rest.starts_with(['|', ')']) {
            let node = self.atom()?;
            nodes.push(self.repetition(node)?);
        }
        Some(Node::Concat(nodes))
    }

    fn repetition(&mut self, mut node: Node) -> Option<Node> {
        loop {
            let (minimum, maximum) = if self.accept("*") {
                (0, None)
            } else if self.accept("+") {
                (1, None)
            } else if self.accept("?") {
                (0, Some(1))
            } else if self.accept("{") {
                let (bounds, rest) = self.rest.split_once('}')?;
                self.rest = rest;
                let (minimum, maximum) = match bounds.split_once(',') {
                    None => (bounds.trim(), Some(bounds.trim())),
                    Some((minimum, maximum)) => (
                        minimum.trim(),
                        Some(maximum.trim()).filter(|maximum| !maximum.is_empty()),
                    ),
                };
                (
                    minimum.parse().ok()?,
                    match maximum {
                        Some(maximum) => Some(maximum.parse().ok()?),
                        None => None,
                    },
                )
            } else {
                return Some(node);
            };
            if maximum.is_some_and(|maximum| maximum < minimum) {
                return None;
            }
            node = Node::Repeat {
                node: Box::new(node),
                minimum,
                maximum,
                is_greedy: self.accept("?") == self.flags.is_ungreedy,
            };
        }
    }

    fn atom(&mut self) -> Option<Node> {
        let flags = self.flags;
        Some(match self.next()? {
            '(' => self.group()?,
            '[' => Node::Character(self.class()?),
            '^' => Node::Assert(if flags.is_multi_line {
                Assertion::LineStart
            } else {
                Assertion::Start
            }),
            '$' => Node::Assert(if flags.is_multi_line {
                Assertion::LineEnd
            } else {
                Assertion::End
            }),
            '.' => Node::Character(Class {
                items: if flags.dot_matches_newline {
                    Vec::new()
                } else {
                    vec![Item::Range('\n', '\n')]
                },
                is_negated: true,
                ignores_case: false,
            }),
            '*' | '+' | '?' | '{' => return None,
            '\\' => match self.rest.chars().next()? {
                'A' => self.assertion(Assertion::Start),
                'z' => self.assertion(Assertion::End),
                'b' => self.assertion(Assertion::WordBoundary),
                'B' => self.assertion(Assertion::NotWordBoundary),
                _ => Node::Character(Class::single(vec![self.escape()?], flags)),
            },
            character => Node::Character(Class::single(
                vec![Item::Range(character, character)],
                flags,
            )),
        })
    }

    fn assertion(&mut self, assertion: Assertion) -> Node {
        self.next();
        Node::Assert(assertion)
    }

    fn escape(&mut self) -> Option<Item> {
        let literal = |character| Item::Range(character, character);
        Some(match self.next()? {
            'd' => Item::Digit(true),
            'D' => Item::Digit(false),
            's' => Item::Space(true),
            'S' => Item::Space(false),
            'w' => Item::Word(true),
            'W' => Item::Word(false),
            'n' => literal('\n'),
            't' => literal('\t'),
            'r' => literal('\r'),
            'f' => literal('\u{c}'),
            'v' => literal('\u{b}'),
            'a' => literal('\u{7}'),
            escape @ ('x' | 'u' | 'U') => {
                let digits = if self.accept("{") {
                    let (digits, rest) = self.rest.split_once('}')?;
                    self.rest = rest;
                    digits
                } else {
                    let length = match escape {
                        'x' => 2,
                        'u' => 4,
                        _ => 8,
                    };
                    let digits = self.rest.get(..length)?;
                    self.rest = &self.rest[length..];
                    digits
                };
                literal(char::from_u32(u32::from_str_radix(digits, 16).ok()?)?)
            }
            character if character.is_ascii() && !character.is_ascii_alphanumeric() => {
                literal(character)
            }
            _ => return None,
        })
    }

    fn class(&mut self) -> Option<Class> {
        self.depth += 1;
        if self.depth > DEPTH_LIMIT {
            return None;
        }
        let is_negated = self.accept("^");
        let mut items = Vec::new();
        loop {
            let item = match self.next()? {
                ']' if !items.is_empty() => break,
                '[' if self.rest.starts_with(':') => return None,
                '[' => Item::Nested(self.class()?),
                '\\' => self.escape()?,
                '&' if self.rest.starts_with('&') => return None,
                character => Item::Range(character, character),
            };
            let is_range = self.rest.starts_with('-') && !self.rest.starts_with("-]");
            items.push(match item {
                Item::Range(first, _) if is_range => {
                    self.next();
                    let last = match self.next()? {
                        '\\' => match self.escape()? {
                            Item::Range(last, _) => last,
                            _ => return None,
                        },
                        '[' | '-' => return None,
                        last => last,
                    };
                    if last < first {
                        return None;
                    }
                    Item::Range(first, last)
                }
                item => item,
            });
        }
        self.depth -= 1;
        Some(Class {
            items,
            is_negated,
            ignores_case: self.flags.ignores_case,
        })
    }

    fn group(&mut self) -> Option<Node> {
        if self.accept("?P<") || self.accept("?<") {
            let (name, rest) = self.rest.split_once('>')?;
            self.rest = rest;
            let is_valid = !name.is_empty()
                && name.chars().all(is_word)
                && !name.starts_with(|first: char| first.is_ascii_digit())
                && !self.group_names.iter().flatten().any(|other| other == name);
            return is_valid.then(|| self.capture(Some(name.to_owned())))?;
        }
        if !self.accept("?") {
            return self.capture(None);
        }
        let mut flags = self.flags;
        let mut value = true;
        loop {
            match self.next()? {
                '-' => value = false,
                'i' => flags.ignores_case = value,
                'm' => flags.is_multi_line = value,
                's' => flags.dot_matches_newline = value,
                'U' => flags.is_ungreedy = value,
                'u' => {}
                ')' => {
                    self.flags = flags;
                    return Some(Node::Empty);
                }
                ':' => {
                    let outer = std::mem::replace(&mut self.flags, flags);
                    let node = self.alternation()?;
                    self.flags = outer;
                    return self.accept(")").then_some(node);
                }
                _ => return None,
            }
        }
    }

    fn capture(&mut self, name: Option<String>) -> Option<Node> {
        let index = self.group_names.len();
        self.group_names.push(name);
        let node = self.alternation()?;
        self.accept(")").then(|| Node::Group(index, Box::new(node)))
    }
}

fn compile(node: &Node, program: &mut Vec<Instruction>) -> Option<()> {
    if program.len() > PROGRAM_LIMIT {
        return None;
    }
    match node {
        Node::Empty => {}
        Node::Character(class) => program.push(Instruction::Character(class.clone())),
        Node::Assert(assertion) => program.push(Instruction::Assert(*assertion)),
        Node::Group(index, node) => {
            program.push(Instruction::Save(index * 2));
            compile(node, program)?;
            program.push(Instruction::Save(index * 2 + 1));
        }
        Node::Concat(nodes) => {
            for node in nodes {
                compile(node, program)?;
            }
        }
        Node::Alternate(nodes) => {
            let mut jumps = Vec::new();
            for (index, node) in nodes.iter().enumerate() {
                let is_last = index + 1 == nodes.len();
                let split = program.len();
                if !is_last {
                    program.push(Instruction::Match);
                }
                compile(node, program)?;
                if !is_last {
                    jumps.push(program.len());
                    program.push(Instruction::Match);
                    program[split] = Instruction::Split(split + 1, program.len());
                }
            }
            let end = program.len();
            for jump in jumps {
                program[jump] = Instruction::Jump(end);
            }
        }
        Node::Repeat {
            node,
            minimum,
            maximum,
            is_greedy,
        } => {
            let split = |inside, outside| {
                if *is_greedy {
                    Instruction::Split(inside, outside)
                } else {
                    Instruction::Split(outside, inside)
                }
            };
            for _ in 0..*minimum {
                compile(node, program)?;
            }
            let Some(maximum) = maximum else {
                let start = program.len();
                program.push(Instruction::Match);
                compile(node, program)?;
                program.push(Instruction::Jump(start));
                program[start] = split(start + 1, program.len());
                return Some(());
            };
            let mut splits = Vec::new();
            for _ in *minimum..*maximum {
                splits.push(program.len());
                program.push(Instruction::Match);
                compile(node, program)?;
            }
            let end = program.len();
            for start in splits {
                program[start] = split(start + 1, end);
            }
        }
    }
    Some(())
}

impl Assertion {
    fn holds(self, text: &str, position: usize) -> bool {
        let before = text[..position].chars().next_back();
        let after = text[position..].chars().next();
        let is_boundary = before.is_some_and(is_word) != after.is_some_and(is_word);
        match self {
            Self::Start => before.is_none(),
            Self::End => after.is_none(),
            Self::LineStart => before.is_none_or(|character| character == '\n'),
            Self::LineEnd => after.is_none_or(|character| character == '\n'),
            Self::WordBoundary => is_boundary,
            Self::NotWordBoundary => !is_boundary,
        }
    }
}

enum Step {
    Run(usize, usize),
    Restore(usize, Option<usize>),
}

impl Regex {
    pub fn new(pattern: &str) -> Option<Self> {
        let mut parser = Parser {
            rest: pattern,
            flags: Flags::default(),
            group_names: vec![None],
            depth: 0,
        };
        let node = parser.alternation()?;
        if !parser.rest.is_empty() {
            return None;
        }
        let mut program = Vec::new();
        compile(&Node::Group(0, Box::new(node)), &mut program)?;
        program.push(Instruction::Match);
        Some(Self {
            program,
            group_names: parser.group_names,
        })
    }

    fn search(&self, text: &str) -> Option<Vec<Option<usize>>> {
        let mut visited = vec![false; self.program.len() * (text.len() + 1)];
        let mut slots = vec![None; self.group_names.len() * 2];
        let mut steps = Vec::new();
        for start in (0..=text.len()).filter(|start| text.is_char_boundary(*start)) {
            steps.push(Step::Run(0, start));
            while let Some(step) = steps.pop() {
                let (mut index, mut position) = match step {
                    Step::Run(index, position) => (index, position),
                    Step::Restore(slot, value) => {
                        slots[slot] = value;
                        continue;
                    }
                };
                loop {
                    let state = index * (text.len() + 1) + position;
                    if std::mem::replace(&mut visited[state], true) {
                        break;
                    }
                    match &self.program[index] {
                        Instruction::Match => return Some(slots),
                        Instruction::Jump(target) => index = *target,
                        Instruction::Split(first, second) => {
                            steps.push(Step::Run(*second, position));
                            index = *first;
                        }
                        Instruction::Save(slot) => {
                            steps.push(Step::Restore(*slot, slots[*slot]));
                            slots[*slot] = Some(position);
                            index += 1;
                        }
                        Instruction::Assert(assertion) if assertion.holds(text, position) => {
                            index += 1;
                        }
                        Instruction::Assert(_) => break,
                        Instruction::Character(class) => {
                            let Some(character) = text[position..]
                                .chars()
                                .next()
                                .filter(|character| class.contains(*character))
                            else {
                                break;
                            };
                            position += character.len_utf8();
                            index += 1;
                        }
                    }
                }
            }
        }
        None
    }

    pub fn find<'t>(&self, text: &'t str) -> Option<&'t str> {
        self.captures(text)?.get(0)
    }

    pub fn captures<'r, 't>(&'r self, text: &'t str) -> Option<Captures<'r, 't>> {
        Some(Captures {
            regex: self,
            text,
            spans: self
                .search(text)?
                .chunks(2)
                .map(|slots| slots[0].zip(slots[1]))
                .collect(),
        })
    }

    pub fn replace(&self, text: &str, replacement: &str) -> String {
        let Some(captures) = self.captures(text) else {
            return text.to_owned();
        };
        let Some((start, end)) = captures.spans[0] else {
            return text.to_owned();
        };
        format!(
            "{}{}{}",
            &text[..start],
            captures.expand(replacement),
            &text[end..]
        )
    }
}

impl<'t> Captures<'_, 't> {
    pub fn get(&self, index: usize) -> Option<&'t str> {
        let (start, end) = (*self.spans.get(index)?)?;
        Some(&self.text[start..end])
    }

    pub fn name(&self, name: &str) -> Option<&'t str> {
        self.get(
            self.regex
                .group_names
                .iter()
                .position(|group| group.as_deref() == Some(name))?,
        )
    }

    fn expand(&self, replacement: &str) -> String {
        let mut expanded = String::new();
        let mut rest = replacement;
        while let Some((before, after)) = rest.split_once('$') {
            expanded.push_str(before);
            if let Some(after) = after.strip_prefix('$') {
                expanded.push('$');
                rest = after;
                continue;
            }
            let braced = after
                .strip_prefix('{')
                .and_then(|after| after.split_once('}'));
            let (name, after) = braced.unwrap_or_else(|| {
                after.split_at(
                    after
                        .find(|character: char| {
                            !character.is_ascii_alphanumeric() && character != '_'
                        })
                        .unwrap_or(after.len()),
                )
            });
            if name.is_empty() {
                expanded.push('$');
            } else {
                expanded.push_str(
                    name.parse()
                        .map_or_else(|_| self.name(name), |index| self.get(index))
                        .unwrap_or_default(),
                );
            }
            rest = after;
        }
        expanded.push_str(rest);
        expanded
    }
}

#[cfg(test)]
mod tests {
    use super::Regex;

    fn find<'t>(pattern: &str, text: &'t str) -> Option<&'t str> {
        Regex::new(pattern)?.find(text)
    }

    fn group(pattern: &str, text: &str, index: usize) -> Option<String> {
        Regex::new(pattern)?
            .captures(text)?
            .get(index)
            .map(str::to_owned)
    }

    fn replace(pattern: &str, text: &str, replacement: &str) -> Option<String> {
        Some(Regex::new(pattern)?.replace(text, replacement))
    }

    #[test]
    fn leftmost_first_match_is_found() {
        assert_eq!(find("a|ab", "xab"), Some("a"));
        assert_eq!(find("ab|a", "xab"), Some("ab"));
        assert_eq!(find("b", "a"), None);
    }

    #[test]
    fn repetitions_are_greedy_unless_marked() {
        assert_eq!(find("a*", "aab"), Some("aa"));
        assert_eq!(find("a+?", "aab"), Some("a"));
        assert_eq!(find("(?U)a+", "aab"), Some("a"));
        assert_eq!(find("a{2}", "aaa"), Some("aa"));
        assert_eq!(find("a{1,2}b?", "aaab"), Some("aa"));
        assert_eq!(find("a{2,}", "aaaa"), Some("aaaa"));
    }

    #[test]
    fn classes_are_matched() {
        assert_eq!(find(r"[^\s@]+", "@ab c"), Some("ab"));
        assert_eq!(find(r"[a-c\]-]+", "xb]-a"), Some("b]-a"));
        assert_eq!(find(r"[]a]+", "x]a"), Some("]a"));
        assert_eq!(find(r"\d+\.\d+", "v1.20"), Some("1.20"));
        assert_eq!(find(r"\W\D\S", "a -b"), Some(" -b"));
        assert_eq!(find(r"[[a-b]c]+", "dabc"), Some("abc"));
        assert_eq!(find(r"\x41\u{42}", "AB"), Some("AB"));
    }

    #[test]
    fn flags_change_matching() {
        assert_eq!(find("(?i)aB", "xAb"), Some("Ab"));
        assert_eq!(find("(?i:a)b", "AB"), None);
        assert_eq!(find("(?s)a.b", "a\nb"), Some("a\nb"));
        assert_eq!(find("a.b", "a\nb"), None);
        assert_eq!(find("(?m)^b$", "a\nb\nc"), Some("b"));
        assert_eq!(find("^b$", "a\nb\nc"), None);
    }

    #[test]
    fn boundaries_are_matched() {
        assert_eq!(find(r"\bb\w", "ab bc"), Some("bc"));
        assert_eq!(find(r"\Bb", "b ab"), Some("b"));
        assert_eq!(find(r"\Ab\z", "b"), Some("b"));
    }

    #[test]
    fn groups_are_captured() {
        assert_eq!(group("(a)|(b)", "b", 1), None);
        assert_eq!(group("(a)|(b)", "b", 2).as_deref(), Some("b"));
        assert_eq!(group("(?:x)(y)", "xy", 1).as_deref(), Some("y"));
        assert_eq!(group("(a|b)+", "ab", 1).as_deref(), Some("b"));
        assert_eq!(group("a", "a", 9), None);
    }

    #[test]
    fn named_group_is_captured() {
        let name = |name| {
            Regex::new("(?P<x>a)(?<y>b)")?
                .captures("ab")?
                .name(name)
                .map(str::to_owned)
        };
        assert_eq!(name("x").as_deref(), Some("a"));
        assert_eq!(name("y").as_deref(), Some("b"));
        assert_eq!(name("z"), None);
    }

    #[test]
    fn nested_repetition_is_linear() {
        assert_eq!(find("^(.*/)*b", &"/".repeat(2000)), None);
        assert_eq!(find("(a*)*b", &"a".repeat(2000)), None);
    }

    #[test]
    fn first_match_is_replaced() {
        assert_eq!(
            replace("(?P<n>b)(c)", "abcbc", "<$2$$${n}$9$>").as_deref(),
            Some("a<c$b$>bc")
        );
        assert_eq!(replace("x", "abc", "y").as_deref(), Some("abc"));
    }

    #[test]
    fn malformed_patterns_are_rejected() {
        for pattern in [
            "(",
            ")",
            "[a",
            "*",
            "a{2,1}",
            "a{x}",
            r"\q",
            "[b-a]",
            "(?P<1>a)",
            "(?P<a>b)(?P<a>c)",
            "(?z)",
            r"\p{L}",
            "a{1000}{1000}",
            "\\",
        ] {
            assert!(Regex::new(pattern).is_none(), "{pattern}");
        }
    }
}
