//! A small tolerant tokenizer and tree for HTML and feed XML. Only what P4 needs: visible
//! text, a selector subset, feed elements. Nothing here touches disk.

pub enum Tok<'a> {
    Open { name: String, attrs: Vec<(String, String)>, empty: bool },
    Close(String),
    Text(&'a str),
    CData(&'a str),
}

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
const INLINE: &[&str] = &["a", "b", "i", "em", "strong", "span", "small", "sup", "sub", "u", "code", "mark", "abbr", "s", "font"];

fn flush<'a>(out: &mut Vec<Tok<'a>>, s: &'a str, from: usize, upto: usize) {
    if upto > from {
        out.push(Tok::Text(&s[from..upto]));
    }
}

fn find_from(s: &str, from: usize, pat: &str) -> Option<usize> {
    s.get(from..)?.find(pat).map(|i| i + from)
}

/// Tokenize. With `html`, the content of `script` and `style` is skipped as raw text.
pub fn tokenize(s: &str, html: bool) -> Vec<Tok<'_>> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut text_start = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &s[i..];
        if rest.starts_with("<!--") {
            flush(&mut out, s, text_start, i);
            i = find_from(s, i + 4, "-->").map_or(b.len(), |e| e + 3);
            text_start = i;
        } else if rest.starts_with("<![CDATA[") {
            flush(&mut out, s, text_start, i);
            let end = find_from(s, i + 9, "]]>");
            out.push(Tok::CData(&s[i + 9..end.unwrap_or(b.len())]));
            i = end.map_or(b.len(), |e| e + 3);
            text_start = i;
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            flush(&mut out, s, text_start, i);
            i = find_from(s, i, ">").map_or(b.len(), |e| e + 1);
            text_start = i;
        } else if rest.starts_with("</") {
            flush(&mut out, s, text_start, i);
            let end = find_from(s, i, ">").unwrap_or(b.len());
            out.push(Tok::Close(s[i + 2..end].trim().to_ascii_lowercase()));
            i = (end + 1).min(b.len());
            text_start = i;
        } else if b.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
            flush(&mut out, s, text_start, i);
            let mut j = i + 1;
            while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'/' && b[j] != b'>' {
                j += 1;
            }
            let name = s[i + 1..j].to_ascii_lowercase();
            let mut attrs = Vec::new();
            let mut empty = false;
            loop {
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j >= b.len() {
                    break;
                }
                match b[j] {
                    b'>' => {
                        j += 1;
                        break;
                    }
                    b'/' => {
                        empty = true;
                        j += 1;
                    }
                    _ => {
                        let ks = j;
                        while j < b.len() && !b[j].is_ascii_whitespace() && !matches!(b[j], b'=' | b'>' | b'/') {
                            j += 1;
                        }
                        let key = s[ks..j].to_ascii_lowercase();
                        while j < b.len() && b[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        let mut val = String::new();
                        if j < b.len() && b[j] == b'=' {
                            j += 1;
                            while j < b.len() && b[j].is_ascii_whitespace() {
                                j += 1;
                            }
                            if j < b.len() && (b[j] == b'"' || b[j] == b'\'') {
                                let q = b[j];
                                let vs = j + 1;
                                j = vs;
                                while j < b.len() && b[j] != q {
                                    j += 1;
                                }
                                val = decode_entities(&s[vs..j.min(b.len())]);
                                j = (j + 1).min(b.len());
                            } else {
                                let vs = j;
                                while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                                    j += 1;
                                }
                                val = decode_entities(&s[vs..j]);
                            }
                        }
                        if !key.is_empty() {
                            attrs.push((key, val));
                        }
                    }
                }
            }
            let raw = html && (name == "script" || name == "style") && !empty;
            out.push(Tok::Open { name: name.clone(), attrs, empty });
            i = j;
            if raw {
                let lower = s[i..].to_ascii_lowercase();
                let close = format!("</{name}");
                i += lower.find(&close).unwrap_or(lower.len());
            }
            text_start = i;
        } else {
            i += 1;
        }
    }
    if text_start < b.len() {
        out.push(Tok::Text(&s[text_start..]));
    }
    out
}

/// Decode the common named entities and numeric references.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let Some(semi) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..semi];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "mdash" => Some('\u{2014}'),
            "ndash" => Some('\u{2013}'),
            "hellip" => Some('\u{2026}'),
            "copy" => Some('\u{a9}'),
            "lsquo" => Some('\u{2018}'),
            "rsquo" => Some('\u{2019}'),
            "ldquo" => Some('\u{201c}'),
            "rdquo" => Some('\u{201d}'),
            "yen" => Some('\u{a5}'),
            "euro" => Some('\u{20ac}'),
            "pound" => Some('\u{a3}'),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub enum Child {
    Node(usize),
    Text(String),
}

pub struct Node {
    pub tag: String,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub parent: Option<usize>,
    pub children: Vec<Child>,
}

pub struct Tree {
    pub nodes: Vec<Node>,
}

impl Tree {
    pub fn parse(html: &str) -> Tree {
        let mut nodes = vec![Node { tag: "#root".into(), id: None, classes: vec![], parent: None, children: vec![] }];
        let mut stack = vec![0usize];
        for t in tokenize(html, true) {
            let top = *stack.last().unwrap_or(&0);
            match t {
                Tok::Text(x) => nodes[top].children.push(Child::Text(decode_entities(x))),
                Tok::CData(x) => nodes[top].children.push(Child::Text(x.to_string())),
                Tok::Open { name, attrs, empty } => {
                    let id = attrs.iter().find(|(k, _)| k == "id").map(|(_, v)| v.clone());
                    let classes = attrs.iter().find(|(k, _)| k == "class").map(|(_, v)| v.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
                    let void = VOID.contains(&name.as_str());
                    let idx = nodes.len();
                    nodes.push(Node { tag: name, id, classes, parent: Some(top), children: vec![] });
                    nodes[top].children.push(Child::Node(idx));
                    if !empty && !void {
                        stack.push(idx);
                    }
                }
                Tok::Close(name) => {
                    if let Some(pos) = stack.iter().rposition(|&n| n != 0 && nodes[n].tag == name) {
                        stack.truncate(pos);
                    }
                }
            }
        }
        Tree { nodes }
    }

    /// Visible text under `idx`, skipping subtrees whose tag is in `skip`.
    pub fn text(&self, idx: usize, skip: &[&str]) -> String {
        let mut out = String::new();
        self.collect(idx, skip, &mut out);
        collapse_ws(&out)
    }

    fn collect(&self, idx: usize, skip: &[&str], out: &mut String) {
        for c in &self.nodes[idx].children {
            match c {
                Child::Text(t) => out.push_str(t),
                Child::Node(n) => {
                    let tag = self.nodes[*n].tag.as_str();
                    if skip.contains(&tag) {
                        continue;
                    }
                    let block = !INLINE.contains(&tag);
                    if block {
                        out.push(' ');
                    }
                    self.collect(*n, skip, out);
                    if block {
                        out.push(' ');
                    }
                }
            }
        }
    }

    /// First node (document order) matching a selector subset: `tag`, `.class`, `#id`,
    /// `tag.class`, and descendant combinations separated by spaces.
    pub fn select_first(&self, selector: &str) -> Option<usize> {
        let parts: Vec<Compound> = selector.split_whitespace().filter(|p| *p != ">").map(Compound::parse).collect();
        let (last, ancestors) = parts.split_last()?;
        (1..self.nodes.len()).find(|&n| {
            if !last.matches(&self.nodes[n]) {
                return false;
            }
            let mut need = ancestors.len();
            let mut cur = self.nodes[n].parent;
            while need > 0 {
                let Some(p) = cur else { return false };
                if ancestors[need - 1].matches(&self.nodes[p]) {
                    need -= 1;
                }
                cur = self.nodes[p].parent;
            }
            true
        })
    }
}

struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

impl Compound {
    fn parse(s: &str) -> Compound {
        let mut c = Compound { tag: None, id: None, classes: vec![] };
        let mut kind = 't';
        let mut cur = String::new();
        let flush = |kind: char, cur: &mut String, c: &mut Compound| {
            if !cur.is_empty() {
                match kind {
                    't' => c.tag = Some(cur.to_ascii_lowercase()),
                    '#' => c.id = Some(cur.clone()),
                    _ => c.classes.push(cur.clone()),
                }
                cur.clear();
            }
        };
        for ch in s.chars() {
            if ch == '.' || ch == '#' {
                flush(kind, &mut cur, &mut c);
                kind = ch;
            } else {
                cur.push(ch);
            }
        }
        flush(kind, &mut cur, &mut c);
        c
    }

    fn matches(&self, n: &Node) -> bool {
        self.tag.as_ref().is_none_or(|t| t == "*" || *t == n.tag) && self.id.as_ref().is_none_or(|i| n.id.as_ref() == Some(i)) && self.classes.iter().all(|c| n.classes.contains(c))
    }
}
