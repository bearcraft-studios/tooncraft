//! A README's Markdown read into blocks of plain words, for a plugin's page: headings, paragraphs,
//! list items, quotes, code and rules. Emphasis, inline code and links are shown as their words (a
//! link's words, not its address); HTML and link definitions are left out. A picture is a block of
//! its own after the words it stands among: its caption and its address as written, which
//! [`page`] turns into where it is, leaving out any that may not show. Nothing in it is followed or
//! run.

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

/// One block: what it is and its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub text: String,
    /// A picture's address (empty for anything else).
    pub picture: String,
}

impl Block {
    fn new(kind: Kind, text: impl Into<String>) -> Block {
        Block { kind, text: text.into(), picture: String::new() }
    }
}

/// The most blocks read, and characters in one.
const MOST_BLOCKS: usize = 2000;
const LONGEST_BLOCK: usize = 8000;
/// The longest caption shown, in characters, and links read inside links' words.
const LONGEST_CAPTION: usize = 200;
const DEEPEST: usize = 4;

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

/// `markdown` read into blocks.
pub fn blocks(markdown: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    // the pictures among the words of the block being gathered, shown after it
    let mut pictures: Vec<Block> = Vec::new();
    // the paragraph or quote being gathered, and the fence of the code being gathered
    let mut open: Option<Block> = None;
    let mut fence: Option<(String, Vec<String>)> = None;
    let mut in_html = false;
    let lines: Vec<&str> = markdown.lines().collect();
    let mut i = 0;
    while let Some(&raw) = lines.get(i) {
        i += 1;
        if out.len() >= MOST_BLOCKS {
            break;
        }
        let line = raw.trim_end();
        if let Some((marker, code)) = &mut fence {
            if line.trim_start().starts_with(marker.as_str()) {
                push(&mut out, Block::new(Kind::Code, code.join("\n")));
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
            flush(&mut out, &mut open, &mut pictures);
            continue;
        }
        if let Some(marker) = ["```", "~~~"].iter().find(|m| trimmed.starts_with(**m)) {
            flush(&mut out, &mut open, &mut pictures);
            let length = trimmed.chars().take_while(|c| marker.starts_with(*c)).count();
            fence = Some((marker.chars().next().map(|c| c.to_string().repeat(length)).unwrap_or_default(), Vec::new()));
            continue;
        }
        if trimmed.starts_with('<')
            && trimmed.get(1..2).is_some_and(|c| c.chars().all(|c| c.is_ascii_alphabetic() || c == '/' || c == '!'))
        {
            flush(&mut out, &mut open, &mut pictures);
            in_html = !trimmed.ends_with('>');
            continue;
        }
        // a link's definition: `[name]: address`
        if trimmed.starts_with('[') && trimmed.contains("]:") {
            continue;
        }
        // a line under a paragraph making it a heading (`===` or `---`)
        if let Some(Block { kind: Kind::Paragraph, text, .. }) = &open {
            let under = |c: char| trimmed.chars().all(|x| x == c);
            let level = if under('=') {
                Some(1)
            } else if under('-') {
                Some(2)
            } else {
                None
            };
            if let Some(level) = level {
                let text = text.clone();
                open = None;
                push(&mut out, Block::new(Kind::Heading(level), text));
                flush(&mut out, &mut open, &mut pictures);
                continue;
            }
        }
        if rule(trimmed) {
            flush(&mut out, &mut open, &mut pictures);
            push(&mut out, Block::new(Kind::Rule, ""));
            continue;
        }
        if let Some((level, words)) = heading(trimmed) {
            flush(&mut out, &mut open, &mut pictures);
            open = Some(Block::new(Kind::Heading(level), said(words, &mut pictures)));
            flush(&mut out, &mut open, &mut pictures);
            continue;
        }
        if let Some(words) = trimmed.strip_prefix('>') {
            if !matches!(open, Some(Block { kind: Kind::Quote, .. })) {
                flush(&mut out, &mut open, &mut pictures);
            }
            let words = said(words.trim_start_matches('>').trim(), &mut pictures);
            match &mut open {
                Some(block) => join(&mut block.text, &words),
                None => open = Some(Block::new(Kind::Quote, words)),
            }
            continue;
        }
        if let Some((number, words)) = item(trimmed) {
            flush(&mut out, &mut open, &mut pictures);
            let depth = u8::try_from((indent / 2).min(3)).unwrap_or(3);
            open = Some(Block::new(Kind::Item { depth, number }, said(words, &mut pictures)));
            continue;
        }
        // a table's row: its cells' words; the line under its head left out
        if trimmed.starts_with('|') {
            flush(&mut out, &mut open, &mut pictures);
            let cells: Vec<String> = trimmed
                .trim_matches('|')
                .split('|')
                .map(|c| said(c.trim(), &mut pictures))
                .filter(|c| !c.is_empty())
                .collect();
            let underline = trimmed.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '));
            if !underline && !cells.is_empty() {
                push(&mut out, Block::new(Kind::Paragraph, cells.join("  ·  ")));
            }
            flush(&mut out, &mut open, &mut pictures);
            continue;
        }
        let mut found = Vec::new();
        let words = said(trimmed, &mut found);
        // a line of pictures alone stands between the words above it and those below
        if words.is_empty() && !found.is_empty() {
            flush(&mut out, &mut open, &mut pictures);
            found.into_iter().for_each(|picture| push(&mut out, picture));
            continue;
        }
        pictures.append(&mut found);
        match &mut open {
            // a line going on with the paragraph, quote or item above
            Some(block) => join(&mut block.text, &words),
            None => open = Some(Block::new(Kind::Paragraph, words)),
        }
    }
    if let Some((_, code)) = fence {
        push(&mut out, Block::new(Kind::Code, code.join("\n")));
    }
    flush(&mut out, &mut open, &mut pictures);
    out
}

fn push(out: &mut Vec<Block>, mut block: Block) {
    if out.len() >= MOST_BLOCKS {
        return;
    }
    if block.text.chars().count() > LONGEST_BLOCK {
        block.text = block.text.chars().take(LONGEST_BLOCK).collect();
    }
    if matches!(block.kind, Kind::Rule | Kind::Code | Kind::Picture) || !block.text.trim().is_empty() {
        out.push(block);
    }
}

/// The block being gathered ends: it, then the pictures that stood among its words.
fn flush(out: &mut Vec<Block>, open: &mut Option<Block>, pictures: &mut Vec<Block>) {
    if let Some(block) = open.take() {
        push(out, block);
    }
    pictures.drain(..).for_each(|picture| push(out, picture));
}

fn join(text: &mut String, more: &str) {
    if !more.is_empty() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(more);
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
    said(text, &mut Vec::new())
}

/// A line's words, as [`inline`] reads them, its pictures added to `pictures`.
fn said(text: &str, pictures: &mut Vec<Block>) -> String {
    let line = Line::new(text);
    let mut out = String::with_capacity(text.len());
    line.read(0, line.chars.len(), 0, &mut out, pictures);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A line's characters, and where each bracket among them closes (`[`, `(` by their pairs, `<` by
/// the next `>`), worked out once, so a line of brackets alone takes no longer than any other.
struct Line {
    chars: Vec<char>,
    shut: Vec<Option<usize>>,
}

/// A link or a picture read: its words, its address if it has one between `(` and `)`, and where it
/// ends (each a range of a line's characters).
struct Link {
    words: (usize, usize),
    address: Option<(usize, usize)>,
    end: usize,
}

impl Line {
    fn new(text: &str) -> Line {
        let chars: Vec<char> = text.chars().collect();
        let mut shut = vec![None; chars.len()];
        let (mut square, mut round, mut angle) = (Vec::new(), Vec::new(), None);
        for (i, &c) in chars.iter().enumerate() {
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
            if let Some(slot) = opened.and_then(|at: usize| shut.get_mut(at)) {
                *slot = Some(i);
            }
        }
        for (i, &c) in chars.iter().enumerate().rev() {
            if c == '>' {
                angle = Some(i);
            } else if c == '<'
                && let Some(slot) = shut.get_mut(i)
            {
                *slot = angle;
            }
        }
        Line { chars, shut }
    }

    fn shut(&self, at: usize) -> Option<usize> {
        self.shut.get(at).copied().flatten()
    }

    fn between(&self, (from, to): (usize, usize)) -> String {
        self.chars.get(from..to).unwrap_or_default().iter().collect()
    }

    /// The link starting at `at` (`[`), past its `(address)` or `[name]`; none if it isn't one.
    fn link(&self, at: usize) -> Option<Link> {
        let close = self.shut(at)?;
        let words = (at + 1, close);
        let (address, end) = match (self.chars.get(close + 1), self.shut(close + 1)) {
            (Some('('), Some(shut)) => (Some((close + 2, shut)), shut + 1),
            (Some('['), Some(shut)) => (None, shut + 1),
            _ => (None, close + 1),
        };
        Some(Link { words, address, end })
    }

    /// A picture's address as written: what is between its brackets, without `<>` around it or the
    /// title after it.
    fn address(&self, at: (usize, usize)) -> String {
        let inside = self.between(at);
        let inside = inside.trim();
        match inside.strip_prefix('<').and_then(|rest| rest.split_once('>')) {
            Some((address, _)) => address.to_owned(),
            None => inside.split_whitespace().next().unwrap_or_default().to_owned(),
        }
    }

    /// The characters from `i` to `to` read into `out`, their pictures into `pictures`; `depth`
    /// links deep.
    fn read(&self, mut i: usize, to: usize, depth: usize, out: &mut String, pictures: &mut Vec<Block>) {
        while let Some(&c) = self.chars.get(i).filter(|_| i < to) {
            match c {
                '\\' if self.chars.get(i + 1).is_some_and(|n| n.is_ascii_punctuation()) => {
                    if let Some(&n) = self.chars.get(i + 1) {
                        out.push(n);
                    }
                    i += 2;
                }
                // a picture: a block of its own
                '!' if self.chars.get(i + 1) == Some(&'[') => match self.link(i + 1) {
                    Some(link) => {
                        if let Some(at) = link.address {
                            let mut caption = String::new();
                            if depth < DEEPEST {
                                self.read(link.words.0, link.words.1, DEEPEST, &mut caption, &mut Vec::new());
                            }
                            let caption: String = caption.chars().take(LONGEST_CAPTION).collect();
                            let caption = caption.split_whitespace().collect::<Vec<_>>().join(" ");
                            pictures.push(Block { picture: self.address(at), ..Block::new(Kind::Picture, caption) });
                        }
                        i = link.end;
                    }
                    None => i += 1,
                },
                '[' => match self.link(i).filter(|_| depth < DEEPEST) {
                    Some(link) => {
                        self.read(link.words.0, link.words.1, depth + 1, out, pictures);
                        i = link.end;
                    }
                    None => {
                        out.push(c);
                        i += 1;
                    }
                },
                '<' => match self.shut(i) {
                    // a tag (or an address in brackets: its words)
                    Some(close) => {
                        let start = self.between((i + 1, close.min(i + 9)));
                        if start.starts_with("http://") || start.starts_with("https://") {
                            out.push_str(&self.between((i + 1, close)));
                        }
                        i = close + 1;
                    }
                    None => {
                        out.push(c);
                        i += 1;
                    }
                },
                '*' | '`' | '~' => i += 1,
                '_' => {
                    // emphasis at a word's edge; inside a word (snake_case) it stays
                    let before = i.checked_sub(1).and_then(|b| self.chars.get(b)).is_some_and(|b| b.is_alphanumeric());
                    let after = self.chars.get(i + 1).is_some_and(|a| a.is_alphanumeric());
                    if before && after {
                        out.push(c);
                    }
                    i += 1;
                }
                '&' => {
                    let entity = [
                        ("&amp;", '&'),
                        ("&lt;", '<'),
                        ("&gt;", '>'),
                        ("&quot;", '"'),
                        ("&#39;", '\''),
                        ("&nbsp;", ' '),
                    ]
                    .iter()
                    .find(|(name, _)| {
                        self.chars.get(i..i + name.len()).is_some_and(|s| s.iter().copied().eq(name.chars()))
                    });
                    match entity {
                        Some((name, to)) => {
                            out.push(*to);
                            i += name.len();
                        }
                        None => {
                            out.push(c);
                            i += 1;
                        }
                    }
                }
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
    }
}
