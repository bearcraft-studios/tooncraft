//! A README's Markdown read into blocks of plain words, for a plugin's page: headings, paragraphs,
//! list items, quotes, code and rules. Emphasis, inline code and links are shown as their words (a
//! link's words, not its address); pictures, HTML and link definitions are left out. Nothing in it
//! is followed or run.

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
}

/// One block: what it is and its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub text: String,
}

/// The most blocks read, and characters in one.
const MOST_BLOCKS: usize = 2000;
const LONGEST_BLOCK: usize = 8000;

/// `markdown` read into blocks.
pub fn blocks(markdown: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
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
                push(&mut out, Block { kind: Kind::Code, text: code.join("\n") });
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
            flush(&mut out, &mut open);
            continue;
        }
        if let Some(marker) = ["```", "~~~"].iter().find(|m| trimmed.starts_with(**m)) {
            flush(&mut out, &mut open);
            let length = trimmed.chars().take_while(|c| marker.starts_with(*c)).count();
            fence = Some((marker.chars().next().map(|c| c.to_string().repeat(length)).unwrap_or_default(), Vec::new()));
            continue;
        }
        if trimmed.starts_with('<')
            && trimmed.get(1..2).is_some_and(|c| c.chars().all(|c| c.is_ascii_alphabetic() || c == '/' || c == '!'))
        {
            flush(&mut out, &mut open);
            in_html = !trimmed.ends_with('>');
            continue;
        }
        // a link's definition: `[name]: address`
        if trimmed.starts_with('[') && trimmed.contains("]:") {
            continue;
        }
        // a line under a paragraph making it a heading (`===` or `---`)
        if let Some(Block { kind: Kind::Paragraph, text }) = &open {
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
                push(&mut out, Block { kind: Kind::Heading(level), text });
                continue;
            }
        }
        if rule(trimmed) {
            flush(&mut out, &mut open);
            push(&mut out, Block { kind: Kind::Rule, text: String::new() });
            continue;
        }
        if let Some((level, words)) = heading(trimmed) {
            flush(&mut out, &mut open);
            push(&mut out, Block { kind: Kind::Heading(level), text: inline(words) });
            continue;
        }
        if let Some(words) = trimmed.strip_prefix('>') {
            let words = inline(words.trim_start_matches('>').trim());
            match &mut open {
                Some(Block { kind: Kind::Quote, text }) => join(text, &words),
                _ => {
                    flush(&mut out, &mut open);
                    open = Some(Block { kind: Kind::Quote, text: words });
                }
            }
            continue;
        }
        if let Some((number, words)) = item(trimmed) {
            flush(&mut out, &mut open);
            let depth = u8::try_from((indent / 2).min(3)).unwrap_or(3);
            open = Some(Block { kind: Kind::Item { depth, number }, text: inline(words) });
            continue;
        }
        // a table's row: its cells' words; the line under its head left out
        if trimmed.starts_with('|') {
            flush(&mut out, &mut open);
            let cells: Vec<String> =
                trimmed.trim_matches('|').split('|').map(|c| inline(c.trim())).filter(|c| !c.is_empty()).collect();
            let underline = trimmed.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '));
            if !underline && !cells.is_empty() {
                push(&mut out, Block { kind: Kind::Paragraph, text: cells.join("  ·  ") });
            }
            continue;
        }
        let words = inline(trimmed);
        match &mut open {
            // a line going on with the paragraph, quote or item above
            Some(block) => join(&mut block.text, &words),
            None => open = Some(Block { kind: Kind::Paragraph, text: words }),
        }
    }
    if let Some((_, code)) = fence {
        push(&mut out, Block { kind: Kind::Code, text: code.join("\n") });
    }
    flush(&mut out, &mut open);
    out
}

fn push(out: &mut Vec<Block>, mut block: Block) {
    if out.len() >= MOST_BLOCKS {
        return;
    }
    if block.text.chars().count() > LONGEST_BLOCK {
        block.text = block.text.chars().take(LONGEST_BLOCK).collect();
    }
    if block.kind == Kind::Rule || block.kind == Kind::Code || !block.text.trim().is_empty() {
        out.push(block);
    }
}

fn flush(out: &mut Vec<Block>, open: &mut Option<Block>) {
    if let Some(block) = open.take() {
        push(out, block);
    }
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
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        match c {
            '\\' if chars.get(i + 1).is_some_and(|n| n.is_ascii_punctuation()) => {
                if let Some(&n) = chars.get(i + 1) {
                    out.push(n);
                }
                i += 2;
            }
            // a picture: left out
            '!' if chars.get(i + 1) == Some(&'[') => {
                i = link_end(&chars, i + 1).map_or(i + 1, |(_, end)| end);
            }
            '[' => match link_end(&chars, i) {
                Some((words, end)) => {
                    out.push_str(&inline(&words));
                    i = end;
                }
                None => {
                    out.push(c);
                    i += 1;
                }
            },
            '<' => {
                // a tag (or an address in brackets: its words)
                let close = chars.get(i..).and_then(|rest| rest.iter().position(|&x| x == '>'));
                match close {
                    Some(close) => {
                        let inside: String = chars.get(i + 1..i + close).unwrap_or_default().iter().collect();
                        if inside.starts_with("http://") || inside.starts_with("https://") {
                            out.push_str(&inside);
                        }
                        i += close + 1;
                    }
                    None => {
                        out.push(c);
                        i += 1;
                    }
                }
            }
            '*' | '`' | '~' => i += 1,
            '_' => {
                // emphasis at a word's edge; inside a word (snake_case) it stays
                let before = i.checked_sub(1).and_then(|b| chars.get(b)).is_some_and(|b| b.is_alphanumeric());
                let after = chars.get(i + 1).is_some_and(|a| a.is_alphanumeric());
                if before && after {
                    out.push(c);
                }
                i += 1;
            }
            '&' => {
                let entity =
                    [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&quot;", '"'), ("&#39;", '\''), ("&nbsp;", ' ')]
                        .iter()
                        .find(|(name, _)| {
                            chars.get(i..i + name.len()).is_some_and(|s| s.iter().copied().eq(name.chars()))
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
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A link starting at `chars[at]` (`[`): its words and where it ends, past `(address)` or
/// `[name]`; none if it isn't one.
fn link_end(chars: &[char], at: usize) -> Option<(String, usize)> {
    let mut depth = 0;
    let mut close = None;
    for (j, &c) in chars.iter().enumerate().skip(at) {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(j);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let words: String = chars.get(at + 1..close)?.iter().collect();
    let (open, shut) = match chars.get(close + 1) {
        Some('(') => ('(', ')'),
        Some('[') => ('[', ']'),
        _ => return Some((words, close + 1)),
    };
    let mut depth = 0;
    for (j, &c) in chars.iter().enumerate().skip(close + 1) {
        if c == open {
            depth += 1;
        } else if c == shut {
            depth -= 1;
            if depth == 0 {
                return Some((words, j + 1));
            }
        }
    }
    Some((words, close + 1))
}
