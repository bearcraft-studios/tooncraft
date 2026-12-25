//! A README's Markdown read into blocks of words, for a plugin's page: headings, paragraphs, list
//! items, quotes, code and rules. A block has its words plain, and in runs that say which are bold,
//! italic, code or a link, and where it leads ([`Run`]); HTML is left out. A picture is a block of
//! its own after the words it stands among: its caption and its address as written, which
//! [`page`] turns into where it is, leaving out any that may not show. Nothing in it is followed or
//! run.

use std::collections::HashMap;

use super::Home;
use super::pictures::{MOST_PICTURES, address};

/// What a block is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A heading, 1 (the largest) to 6.
    Heading(u8),
    Paragraph,
    /// A list item, how deep (0 at the left) and its number if the list is numbered.
    Item {
        depth: u8,
        number: Option<u32>,
    },
    Quote,
    /// Code, its lines as written.
    Code,
    /// A line across.
    Rule,
    /// A picture: its words are its caption, and [`Block::picture`] its address.
    Picture,
}

/// Some of a block's words, all in one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    /// Code among the words, for a fixed-width face.
    pub code: bool,
    /// The web page they lead to, if they are a link: http or https ([`web_address`]).
    pub link: Option<String>,
}

/// One block: what it is and its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub text: String,
    /// The same words in their styles, in their order (none for code, a line across or a picture).
    pub runs: Vec<Run>,
    /// A picture's address (empty for anything else).
    pub picture: String,
}

impl Block {
    fn new(kind: Kind, text: impl Into<String>) -> Block {
        Block { kind, text: text.into(), runs: Vec::new(), picture: String::new() }
    }

    fn of(kind: Kind, runs: Vec<Run>) -> Block {
        Block { kind, text: runs.iter().map(|r| r.text.as_str()).collect(), runs, picture: String::new() }
    }
}

/// The most blocks read, and characters in one.
const MOST_BLOCKS: usize = 2000;
const LONGEST_BLOCK: usize = 8000;
/// The longest caption shown, in characters, and links read inside links' words.
const LONGEST_CAPTION: usize = 200;
const DEEPEST: usize = 4;
/// The longest address a link leads to, the longest name of one defined apart, and the most links
/// of a README: any past them show as their words.
const LONGEST_ADDRESS: usize = 2000;
const LONGEST_NAME: usize = 200;
const MOST_LINKS: usize = 1000;

/// `address` as a link may open it: a web page's, http or https, whole and in one piece; none for
/// any other (`javascript:`, `file:`, a path).
pub fn web_address(address: &str) -> Option<String> {
    let scheme = ["https://", "http://"]
        .into_iter()
        .find(|s| address.get(..s.len()).is_some_and(|start| start.eq_ignore_ascii_case(s)))?;
    let rest = address.get(scheme.len()..)?.replace("&amp;", "&");
    let whole = !rest.is_empty() && rest.len() <= LONGEST_ADDRESS;
    (whole && !rest.chars().any(|c| c.is_whitespace() || c.is_control())).then(|| format!("{scheme}{rest}"))
}

/// The README `markdown` of the plugin at `home` read into blocks, for its page: its pictures where
/// [`address`] says they are, at most [`MOST_PICTURES`], the rest left out.
pub fn page(markdown: &str, home: &Home) -> Vec<Block> {
    let mut shown = 0;
    let mut out = blocks(markdown);
    out.retain_mut(|block| {
        if block.kind != Kind::Picture {
            return true;
        }
        match address(home, &block.picture).filter(|_| shown < MOST_PICTURES) {
            Some(at) => {
                shown += 1;
                block.picture = at;
                true
            }
            None => false,
        }
    });
    out
}

/// The block being gathered: what it is and its lines as written, read once it ends (what marks
/// words may go from one line to the next).
struct Open {
    kind: Kind,
    raw: String,
}

/// The blocks read so far, the one being gathered, and the README's links.
#[derive(Default)]
struct Reader {
    out: Vec<Block>,
    open: Option<Open>,
    /// Addresses defined on lines of their own (`[name]: address`), by name in lower case.
    defined: HashMap<String, String>,
    links: usize,
}

/// `markdown` read into blocks.
pub fn blocks(markdown: &str) -> Vec<Block> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut reader = Reader { defined: lines.iter().filter_map(|l| definition(l)).collect(), ..Reader::default() };
    // the fence of the code being gathered, and how far in the items of the lists around stand
    let mut fence: Option<(String, Vec<String>)> = None;
    let mut levels: Vec<usize> = Vec::new();
    let mut in_html = false;
    for raw in lines {
        if reader.out.len() >= MOST_BLOCKS {
            break;
        }
        let line = raw.trim_end();
        if let Some((marker, code)) = &mut fence {
            if line.trim_start().starts_with(marker.as_str()) {
                reader.push(Block::new(Kind::Code, code.join("\n")));
                fence = None;
            } else {
                code.push(line.to_owned());
            }
            continue;
        }
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        // an HTML block, to its blank line
        if in_html {
            in_html = !trimmed.is_empty();
            continue;
        }
        if trimmed.is_empty() {
            reader.flush();
            continue;
        }
        if let Some(marker) = ["```", "~~~"].iter().find(|m| trimmed.starts_with(**m)) {
            reader.flush();
            let length = trimmed.chars().take_while(|c| marker.starts_with(*c)).count();
            fence = Some((marker.chars().next().map(|c| c.to_string().repeat(length)).unwrap_or_default(), Vec::new()));
            continue;
        }
        // (an address between `<` and `>` is a link)
        if trimmed.starts_with('<')
            && trimmed.get(1..2).is_some_and(|c| c.chars().all(|c| c.is_ascii_alphabetic() || c == '/' || c == '!'))
            && !trimmed.starts_with("<http://")
            && !trimmed.starts_with("<https://")
        {
            reader.flush();
            in_html = !trimmed.ends_with('>');
            continue;
        }
        if definition(trimmed).is_some() {
            continue;
        }
        // a line under a paragraph making it a heading (`===` or `---`)
        if let Some(open) = reader.open.as_mut().filter(|open| open.kind == Kind::Paragraph) {
            let under = |c: char| trimmed.chars().all(|x| x == c);
            let level = if under('=') {
                Some(1)
            } else if under('-') {
                Some(2)
            } else {
                None
            };
            if let Some(level) = level {
                open.kind = Kind::Heading(level);
                reader.flush();
                continue;
            }
        }
        if rule(trimmed) {
            levels.clear();
            reader.flush();
            reader.push(Block::new(Kind::Rule, ""));
            continue;
        }
        if let Some((level, words)) = heading(trimmed) {
            levels.clear();
            reader.begin(Kind::Heading(level), words, false);
            reader.flush();
            continue;
        }
        if let Some(words) = trimmed.strip_prefix('>') {
            let words = words.trim_start_matches('>').trim();
            // (a line of the mark alone: another paragraph of the quote)
            if words.is_empty() {
                reader.flush();
            } else if reader.open.as_ref().is_some_and(|open| open.kind == Kind::Quote) {
                reader.go_on(words, breaks(raw));
            } else {
                reader.begin(Kind::Quote, words, breaks(raw));
            }
            continue;
        }
        if let Some((number, words)) = item(trimmed) {
            // under the items that stand further left
            while levels.last().is_some_and(|&at| at >= indent) {
                levels.pop();
            }
            let depth = u8::try_from(levels.len().min(3)).unwrap_or(3);
            levels.push(indent);
            reader.begin(Kind::Item { depth, number }, words, breaks(raw));
            continue;
        }
        // a table's row: its cells' words; the line under its head left out
        if trimmed.starts_with('|') {
            reader.flush();
            if !trimmed.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
                reader.row(trimmed);
            }
            continue;
        }
        // a line of pictures alone stands between the words above it and those below
        if trimmed.contains("![") {
            let (runs, pictures) = reader.said(trimmed);
            if runs.is_empty() && !pictures.is_empty() {
                reader.flush();
                pictures.into_iter().for_each(|picture| reader.push(picture));
                continue;
            }
        }
        if reader.open.is_some() {
            // a line going on with the paragraph, quote or item above
            reader.go_on(trimmed, breaks(raw));
        } else {
            if indent < 2 {
                levels.clear();
            }
            reader.begin(Kind::Paragraph, trimmed, breaks(raw));
        }
    }
    if let Some((_, code)) = fence {
        reader.push(Block::new(Kind::Code, code.join("\n")));
    }
    reader.flush();
    reader.out
}

/// A link's address defined on a line of its own, `[name]: address`: its name in lower case, and it.
fn definition(line: &str) -> Option<(String, String)> {
    let (name, address) = line.trim().strip_prefix('[')?.split_once("]:")?;
    let address = address.split_whitespace().next().unwrap_or_default();
    Some((name.to_lowercase(), address.trim_start_matches('<').trim_end_matches('>').to_owned()))
}

/// Whether `line` ends in what starts a new line of its block: two spaces or a backslash.
fn breaks(line: &str) -> bool {
    line.ends_with("  ") || line.ends_with('\\')
}

impl Reader {
    fn push(&mut self, mut block: Block) {
        if self.out.len() >= MOST_BLOCKS {
            return;
        }
        if block.text.chars().count() > LONGEST_BLOCK {
            block.text = block.text.chars().take(LONGEST_BLOCK).collect();
        }
        if matches!(block.kind, Kind::Rule | Kind::Code | Kind::Picture) || !block.text.trim().is_empty() {
            self.out.push(block);
        }
    }

    /// A block starts, with these words; the one before ends.
    fn begin(&mut self, kind: Kind, words: &str, breaks: bool) {
        self.flush();
        self.open = Some(Open { kind, raw: String::new() });
        self.go_on(words, breaks);
    }

    /// The block being gathered goes on with a line of words, and a new line after it if it [`breaks`].
    fn go_on(&mut self, words: &str, breaks: bool) {
        if let Some(open) = &mut self.open {
            open.raw.push_str(if breaks { words.trim_end_matches('\\') } else { words });
            open.raw.push(if breaks { '\n' } else { ' ' });
        }
    }

    /// The block being gathered ends: it, then the pictures that stood among its words.
    fn flush(&mut self) {
        if let Some(open) = self.open.take() {
            let (runs, pictures) = self.said(&open.raw);
            self.push(Block::of(open.kind, runs));
            pictures.into_iter().for_each(|picture| self.push(picture));
        }
    }

    /// A table's row, as a paragraph of its cells' words, and their pictures after it.
    fn row(&mut self, line: &str) {
        let (mut runs, mut pictures) = (Vec::new(), Vec::new());
        for cell in line.trim_matches('|').split('|') {
            let (mut words, mut found) = self.said(cell);
            pictures.append(&mut found);
            if !words.is_empty() && !runs.is_empty() {
                runs.push(Run { text: "  \u{b7}  ".to_owned(), ..Run::default() });
            }
            runs.append(&mut words);
        }
        self.push(Block::of(Kind::Paragraph, runs));
        pictures.into_iter().for_each(|picture| self.push(picture));
    }

    /// `text`'s words in their styles, and its pictures.
    fn said(&mut self, text: &str) -> (Vec<Run>, Vec<Block>) {
        let line = Line::new(text);
        let mut words = Words::default();
        let mut pictures = Vec::new();
        line.read((0, line.chars.len()), 0, None, self, &mut words, &mut pictures);
        (words.runs(), pictures)
    }

    /// A link to `address` among `words`: which it is; none once the README has [`MOST_LINKS`], or
    /// if it may not open.
    fn lead(&mut self, address: &str, words: &mut Words) -> Option<usize> {
        let address = web_address(address).filter(|_| self.links < MOST_LINKS)?;
        self.links += 1;
        words.links.push(address);
        Some(words.links.len() - 1)
    }
}

/// `***`, `---` or `___`, three or more, spaces between allowed.
fn rule(line: &str) -> bool {
    let marks: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3 && ['*', '-', '_'].iter().any(|&m| marks.chars().all(|c| c == m))
}

/// `# words` to `###### words`: the level and the words, closing `#`s dropped.
fn heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.chars().take_while(|&c| c == '#').count();
    let rest = line.get(hashes..)?;
    if !(1..=6).contains(&hashes) || !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    Some((u8::try_from(hashes).ok()?, rest.trim().trim_end_matches('#').trim_end()))
}

/// `- words`, `* words`, `+ words`, `1. words` or `1) words`: its number, if any, and its words.
fn item(line: &str) -> Option<(Option<u32>, &str)> {
    for mark in ["- ", "* ", "+ "] {
        if let Some(words) = line.strip_prefix(mark) {
            // a task's box
            let words = ["[ ] ", "[x] ", "[X] "].iter().find_map(|b| words.strip_prefix(b)).unwrap_or(words);
            return Some((None, words.trim()));
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let rest = line.get(digits..)?;
    let words = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))?;
    let number = line.get(..digits)?.parse().ok()?;
    (1..=9).contains(&digits).then_some((Some(number), words.trim()))
}

/// A line's words: emphasis, inline code and links shown as their words, pictures and HTML tags
/// left out, escapes and the common entities read.
pub fn inline(text: &str) -> String {
    Block::of(Kind::Paragraph, Reader::default().said(text).0).text
}

/// How some words look: whether bold, italic and code, and which of the links they are.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Style {
    bold: bool,
    italic: bool,
    code: bool,
    link: Option<usize>,
}

/// The words read so far, in their styles, white space among them as one space or one new line and
/// none at either end; at most [`LONGEST_BLOCK`] characters.
#[derive(Default)]
struct Words {
    runs: Vec<(Style, String)>,
    links: Vec<String>,
    /// White space before the next word, if there is any.
    gap: Option<(char, Style)>,
    length: usize,
}

impl Words {
    fn put(&mut self, c: char, style: Style) {
        if c.is_whitespace() {
            let new_line = c == '\n' || matches!(self.gap, Some(('\n', _)));
            let style = self.gap.map_or(style, |(_, first)| first);
            self.gap = (self.length > 0).then_some((if new_line { '\n' } else { ' ' }, style));
            return;
        }
        if let Some((gap, style)) = self.gap.take() {
            self.add(gap, style);
        }
        self.add(c, style);
    }

    fn add(&mut self, c: char, style: Style) {
        if self.length >= LONGEST_BLOCK {
            return;
        }
        self.length += 1;
        match self.runs.last_mut() {
            Some((last, text)) if *last == style => text.push(c),
            _ => self.runs.push((style, c.to_string())),
        }
    }

    fn runs(self) -> Vec<Run> {
        let link = |at: Option<usize>| at.and_then(|at| self.links.get(at)).cloned();
        self.runs
            .into_iter()
            .map(|(s, text)| Run { text, bold: s.bold, italic: s.italic, code: s.code, link: link(s.link) })
            .collect()
    }
}

/// A block's characters, and what stands where among them, worked out once, so one of brackets or
/// stars alone takes no longer than any other.
struct Line {
    chars: Vec<char>,
    /// Where each bracket closes (`[`, `(` by their pairs, `<` by the next `>`).
    shut: Vec<Option<usize>>,
    /// Where code starts: how many backticks, and where those that end it start.
    code: Vec<Option<(usize, usize)>>,
    /// The stars and underscores that mark words, not shown.
    marks: Vec<bool>,
    bold: Vec<bool>,
    italic: Vec<bool>,
}

/// A link or a picture read: its words, its address if it has one between `(` and `)`, or the name
/// it is defined by between `[` and `]`, and where it ends (each a range of a line's characters).
struct Link {
    words: (usize, usize),
    address: Option<(usize, usize)>,
    name: Option<(usize, usize)>,
    end: usize,
}

/// Stars or underscores that may start bold or italic words: where, and how many are left.
struct Mark {
    at: usize,
    left: usize,
}

fn set<T>(all: &mut [T], at: usize, to: T) {
    if let Some(slot) = all.get_mut(at) {
        *slot = to;
    }
}

/// Where code among `chars` starts, each by its backticks, up to the next as many.
fn code_spans(chars: &[char]) -> Vec<Option<(usize, usize)>> {
    let mut code = vec![None; chars.len()];
    let mut next: HashMap<usize, usize> = HashMap::new();
    let mut end = chars.len();
    while end > 0 {
        let ticks = chars.get(..end).unwrap_or_default().iter().rev().take_while(|&&c| c == '`').count();
        end -= ticks.max(1);
        if ticks > 0 {
            set(&mut code, end, next.insert(ticks, end).map(|close| (ticks, close)));
        }
    }
    code
}

impl Line {
    fn new(text: &str) -> Line {
        let chars: Vec<char> = text.chars().collect();
        let n = chars.len();
        let mut line = Line {
            code: code_spans(&chars),
            chars,
            shut: vec![None; n],
            marks: vec![false; n],
            bold: vec![false; n],
            italic: vec![false; n],
        };
        // what stands for itself: code, and what a backslash is before
        let mut plain = vec![false; n];
        let mut i = 0;
        while i < n {
            let end = if line.escaped(i).is_some() {
                i + 2
            } else if let Some((ticks, close)) = line.code_at(i) {
                close + ticks
            } else {
                i += 1;
                continue;
            };
            plain.get_mut(i..end).unwrap_or_default().fill(true);
            i = end;
        }
        line.pair_brackets(&plain);
        line.pair_marks(&plain);
        line
    }

    fn pair_brackets(&mut self, plain: &[bool]) {
        let (mut square, mut round, mut angle) = (Vec::new(), Vec::new(), None);
        let marks = |i: usize| plain.get(i) == Some(&false);
        for (i, &c) in self.chars.iter().enumerate().filter(|(i, _)| marks(*i)) {
            let opened = match c {
                '[' => {
                    square.push(i);
                    None
                }
                '(' => {
                    round.push(i);
                    None
                }
                ']' => square.pop(),
                ')' => round.pop(),
                _ => None,
            };
            if let Some(at) = opened {
                set(&mut self.shut, at, Some(i));
            }
        }
        for (i, &c) in self.chars.iter().enumerate().rev().filter(|(i, _)| marks(*i)) {
            let tag = |next: &char| next.is_ascii_alphabetic() || matches!(next, '/' | '!' | '?');
            if c == '>' {
                angle = Some(i);
            } else if c == '<' && self.chars.get(i + 1).is_some_and(tag) {
                set(&mut self.shut, i, angle);
            }
        }
    }

    /// The stars and underscores that mark bold and italic words found, each start with its end.
    fn pair_marks(&mut self, plain: &[bool]) {
        let n = self.chars.len();
        // (what bold and italic change by at each character, summed at the end)
        let (mut bold, mut italic) = (vec![0_i32; n + 1], vec![0_i32; n + 1]);
        let (mut stars, mut underscores): (Vec<Mark>, Vec<Mark>) = (Vec::new(), Vec::new());
        let mut i = 0;
        while let Some(&c) = self.chars.get(i) {
            if plain.get(i) == Some(&true) {
                i += 1;
                continue;
            }
            // (none are looked for in an address or a tag)
            let past = match c {
                ']' if self.chars.get(i + 1) == Some(&'(') => self.shut(i + 1).map(|shut| shut + 1),
                '<' => self.shut(i).map(|shut| shut + 1),
                'h' | 'H' => self.bare_address(i, n),
                _ => None,
            };
            if let Some(past) = past {
                i = past;
                continue;
            }
            if !matches!(c, '*' | '_') {
                i += 1;
                continue;
            }
            let mut left = self.chars.iter().skip(i).take_while(|&&x| x == c).count();
            let mut at = i;
            i += left;
            let before = at.checked_sub(1).and_then(|b| self.chars.get(b)).copied().unwrap_or(' ');
            let after = self.chars.get(i).copied().unwrap_or(' ');
            // an underscore inside a word (snake_case) marks nothing
            let inside = |other: char| c == '_' && other.is_alphanumeric();
            let starts = !after.is_whitespace() && !inside(before);
            let ends = !before.is_whitespace() && !inside(after);
            let (own, other) = if c == '*' { (&mut stars, &mut underscores) } else { (&mut underscores, &mut stars) };
            while ends && left > 0 {
                let Some(start) = own.last_mut() else { break };
                // (those of the other kind started since mark nothing)
                while other.last().is_some_and(|m| m.at > start.at) {
                    other.pop();
                }
                let both = if left >= 2 && start.left >= 2 { 2 } else { 1 };
                let from = start.at + start.left;
                for k in 0..both {
                    set(&mut self.marks, from - 1 - k, true);
                    set(&mut self.marks, at + k, true);
                }
                let changes = if both == 2 { &mut bold } else { &mut italic };
                for (place, by) in [(from, 1), (at, -1)] {
                    if let Some(change) = changes.get_mut(place) {
                        *change += by;
                    }
                }
                start.left -= both;
                if start.left == 0 {
                    own.pop();
                }
                at += both;
                left -= both;
            }
            if starts && left > 0 {
                own.push(Mark { at, left });
            }
        }
        for (changes, shown) in [(bold, &mut self.bold), (italic, &mut self.italic)] {
            let mut deep = 0;
            for (change, shown) in changes.into_iter().zip(shown.iter_mut()) {
                deep += change;
                *shown = deep > 0;
            }
        }
    }

    fn shut(&self, at: usize) -> Option<usize> {
        self.shut.get(at).copied().flatten()
    }

    fn code_at(&self, at: usize) -> Option<(usize, usize)> {
        self.code.get(at).copied().flatten()
    }

    fn between(&self, (from, to): (usize, usize)) -> String {
        self.chars.get(from..to).unwrap_or_default().iter().collect()
    }

    /// The mark after the backslash at `at`, if there is a backslash there and a mark after it.
    fn escaped(&self, at: usize) -> Option<char> {
        let next = self.chars.get(at + 1).copied().filter(char::is_ascii_punctuation)?;
        (self.chars.get(at) == Some(&'\\')).then_some(next)
    }

    /// Where the web address written out from `at` ends, by `to`; none if none starts there.
    fn bare_address(&self, at: usize, to: usize) -> Option<usize> {
        if at.checked_sub(1).and_then(|b| self.chars.get(b)).is_some_and(|b| b.is_alphanumeric()) {
            return None;
        }
        let start = self.between((at, to.min(at + 8))).to_ascii_lowercase();
        let first = at + ["https://", "http://"].into_iter().find(|s| start.starts_with(s))?.len();
        let (mut end, mut round) = (first, 0_usize);
        while let Some(&c) = self.chars.get(end).filter(|_| end < to) {
            match c {
                '(' => round += 1,
                ')' if round > 0 => round -= 1,
                ')' | '[' | ']' | '<' | '>' | '`' | '"' | '|' => break,
                c if c.is_whitespace() => break,
                _ => {}
            }
            end += 1;
        }
        // (the sentence's marks after it aren't its)
        let after = |c: &char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '_' | '~');
        while end > first && self.chars.get(end - 1).is_some_and(after) {
            end -= 1;
        }
        (end > first).then_some(end)
    }

    /// The link starting at `at` (`[`), past its `(address)` or `[name]`; none if it isn't one.
    fn link(&self, at: usize) -> Option<Link> {
        let close = self.shut(at)?;
        let words = (at + 1, close);
        let (address, name, end) = match (self.chars.get(close + 1), self.shut(close + 1)) {
            (Some('('), Some(shut)) => (Some((close + 2, shut)), None, shut + 1),
            // (`[words][]`: defined by its words)
            (Some('['), Some(shut)) if shut == close + 2 => (None, Some(words), shut + 1),
            (Some('['), Some(shut)) => (None, Some((close + 2, shut)), shut + 1),
            _ => (None, Some(words), close + 1),
        };
        Some(Link { words, address, name, end })
    }

    /// Where `link` leads, as written: what is between its brackets, without `<>` around it or the
    /// title after it, or what its name is defined as.
    fn address(&self, link: &Link, defined: &HashMap<String, String>) -> Option<String> {
        if let Some(name) = link.name {
            let short = !defined.is_empty() && name.1 - name.0 <= LONGEST_NAME;
            return short.then(|| self.between(name).to_lowercase()).and_then(|name| defined.get(&name).cloned());
        }
        let inside = self.between(link.address?);
        let inside = inside.trim();
        Some(match inside.strip_prefix('<').and_then(|rest| rest.split_once('>')) {
            Some((address, _)) => address.to_owned(),
            None => inside.split_whitespace().next().unwrap_or_default().to_owned(),
        })
    }

    /// The characters from `i` to `to` read into `out`, their pictures into `pictures`; `depth`
    /// links deep, in the link `link` if they are in one.
    fn read(
        &self,
        (mut i, to): (usize, usize),
        depth: usize,
        link: Option<usize>,
        reader: &mut Reader,
        out: &mut Words,
        pictures: &mut Vec<Block>,
    ) {
        while let Some(&c) = self.chars.get(i).filter(|_| i < to) {
            let on = |all: &[bool]| all.get(i) == Some(&true);
            let style = Style { bold: on(&self.bold), italic: on(&self.italic), code: false, link };
            if on(&self.marks) {
                i += 1;
                continue;
            }
            if let Some(escaped) = self.escaped(i) {
                out.put(escaped, style);
                i += 2;
                continue;
            }
            if let Some((ticks, close)) = self.code_at(i) {
                self.between((i + ticks, close)).chars().for_each(|c| out.put(c, Style { code: true, ..style }));
                i = close + ticks;
                continue;
            }
            // what more than one character says, and where it ends
            let end = match c {
                '!' if self.chars.get(i + 1) == Some(&'[') => self.picture(i + 1, depth, reader, pictures),
                '[' if depth < DEEPEST => self.link(i).and_then(|found| {
                    let address = self.address(&found, &reader.defined);
                    // (words in brackets that lead nowhere keep them)
                    if address.is_none() && found.end == found.words.1 + 1 {
                        return None;
                    }
                    let leads = address.and_then(|a| reader.lead(&a, out));
                    self.read(found.words, depth + 1, leads.or(link), reader, out, pictures);
                    Some(found.end)
                }),
                // a tag (or an address in brackets: its words)
                '<' => self.shut(i).map(|close| {
                    let start = self.between((i + 1, close.min(i + 9))).to_ascii_lowercase();
                    if start.starts_with("http://") || start.starts_with("https://") {
                        self.put_address((i + 1, close), style, reader, out);
                    } else if start.trim_end_matches(['/', ' ']) == "br" {
                        out.put('\n', style);
                    }
                    close + 1
                }),
                'h' | 'H' => self.bare_address(i, to).inspect(|&end| self.put_address((i, end), style, reader, out)),
                // words struck out show as words
                '~' if self.chars.get(i + 1) == Some(&'~') => Some(i + 2),
                '&' => {
                    [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&quot;", '"'), ("&#39;", '\''), ("&nbsp;", ' ')]
                        .into_iter()
                        .find(|(name, _)| {
                            self.chars.get(i..i + name.len()).is_some_and(|s| s.iter().copied().eq(name.chars()))
                        })
                        .map(|(name, is)| {
                            out.put(is, style);
                            i + name.len()
                        })
                }
                _ => None,
            };
            i = end.unwrap_or_else(|| {
                out.put(c, style);
                i + 1
            });
        }
    }

    /// The picture whose words' bracket is at `at`, a block of its own with its caption, if it has an
    /// address; where it ends.
    fn picture(&self, at: usize, depth: usize, reader: &mut Reader, pictures: &mut Vec<Block>) -> Option<usize> {
        let found = self.link(at)?;
        if let Some(picture) = self.address(&found, &reader.defined) {
            let mut caption = Words::default();
            if depth < DEEPEST {
                self.read(found.words, DEEPEST, None, reader, &mut caption, &mut Vec::new());
            }
            let caption: String = caption.runs().iter().flat_map(|r| r.text.chars()).take(LONGEST_CAPTION).collect();
            pictures.push(Block { picture, ..Block::new(Kind::Picture, caption.trim_end()) });
        }
        Some(found.end)
    }

    /// A web address written out, as a link to itself (or in the link it is in).
    fn put_address(&self, at: (usize, usize), style: Style, reader: &mut Reader, out: &mut Words) {
        let address = self.between(at);
        let link = style.link.or_else(|| reader.lead(&address, out));
        address.chars().for_each(|c| out.put(c, Style { link, ..style }));
    }
}
