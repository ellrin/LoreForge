//! P4 — robots.txt: groups by user-agent (ours, else `*`), Allow/Disallow with longest-match
//! precedence, `*` and `$` patterns, Crawl-delay. A missing file (404) allows everything; a
//! 5xx or a timeout disallows for this run.

use std::time::Duration;

/// Parsed rules for one host. `rules` are (allow, pattern) pairs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Robots {
    pub rules: Vec<(bool, String)>,
    pub crawl_delay: Option<Duration>,
}

struct Group {
    agents: Vec<String>,
    rules: Vec<(bool, String)>,
    delay: Option<f64>,
}

impl Robots {
    pub fn parse(text: &str, user_agent: &str) -> Robots {
        // The product token: "LoreChron/0.1 (...)" -> "lorechron".
        let token = user_agent.split(|c: char| c == '/' || c.is_whitespace()).next().unwrap_or("").to_lowercase();
        let mut groups: Vec<Group> = Vec::new();
        let mut last_was_agent = false;
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            let Some((k, v)) = line.split_once(':') else { continue };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match key.as_str() {
                "user-agent" => {
                    if last_was_agent && let Some(g) = groups.last_mut() {
                        g.agents.push(val.to_lowercase());
                    } else {
                        groups.push(Group { agents: vec![val.to_lowercase()], rules: Vec::new(), delay: None });
                    }
                    last_was_agent = true;
                }
                "allow" | "disallow" => {
                    last_was_agent = false;
                    if let Some(g) = groups.last_mut()
                        && !val.is_empty()
                    {
                        g.rules.push((key == "allow", val.to_string()));
                    }
                }
                "crawl-delay" => {
                    last_was_agent = false;
                    if let (Some(g), Ok(d)) = (groups.last_mut(), val.parse::<f64>()) {
                        g.delay = Some(d);
                    }
                }
                _ => {}
            }
        }
        let specific = |g: &Group| g.agents.iter().any(|a| !a.is_empty() && a != "*" && token.contains(a.as_str()));
        let star = |g: &Group| g.agents.iter().any(|a| a == "*");
        let any_specific = groups.iter().any(specific);
        let mut out = Robots::default();
        for g in groups.iter().filter(|g| if any_specific { specific(g) } else { star(g) }) {
            out.rules.extend(g.rules.iter().cloned());
            if out.crawl_delay.is_none()
                && let Some(d) = g.delay
                && d.is_finite()
                && d >= 0.0
            {
                out.crawl_delay = Some(Duration::from_secs_f64(d));
            }
        }
        out
    }

    pub fn allow_all() -> Robots {
        Robots::default()
    }

    pub fn deny_all() -> Robots {
        Robots { rules: vec![(false, "/".to_string())], crawl_delay: None }
    }

    /// Is this path (with query) allowed? Longest matching pattern wins; Allow wins a tie.
    pub fn allowed(&self, path: &str) -> bool {
        let mut best: Option<(usize, bool)> = None;
        for (allow, pat) in &self.rules {
            let (p, anchored) = match pat.strip_suffix('$') {
                Some(p) => (p, true),
                None => (pat.as_str(), false),
            };
            if glob(p.as_bytes(), path.as_bytes(), anchored) {
                let len = pat.len();
                best = match best {
                    None => Some((len, *allow)),
                    Some((l, a)) if len > l || (len == l && *allow && !a) => Some((len, *allow)),
                    keep => keep,
                };
            }
        }
        best.is_none_or(|(_, a)| a)
    }
}

/// Prefix match with `*` wildcards; `anchored` demands the whole string.
fn glob(p: &[u8], s: &[u8], anchored: bool) -> bool {
    match p.first() {
        None => !anchored || s.is_empty(),
        Some(b'*') => (0..=s.len()).any(|k| glob(&p[1..], &s[k..], anchored)),
        Some(c) => s.first() == Some(c) && glob(&p[1..], &s[1..], anchored),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const UA: &str = "LoreChron/0.1 (personal archive; low rate)";

    #[test]
    fn robots_longest_match_allow_wins_tie() {
        let r = Robots::parse("User-agent: *\nDisallow: /a/\nAllow: /a/b/\nDisallow: /tie\nAllow: /tie\n", UA);
        assert!(!r.allowed("/a/x"));
        assert!(r.allowed("/a/b/x"));
        assert!(r.allowed("/tie"));
        assert!(r.allowed("/other"));
    }

    #[test]
    fn robots_wildcards_and_end_anchor() {
        let r = Robots::parse("User-agent: *\nDisallow: /*.pdf$\nDisallow: /p*/secret\nDisallow:\n", UA);
        assert!(!r.allowed("/docs/a.pdf"));
        assert!(r.allowed("/docs/a.pdf?x=1"));
        assert!(!r.allowed("/priv/secret"));
        assert!(r.allowed("/priv/open"));
        assert!(Robots::parse("User-agent: *\nDisallow:\n", UA).allowed("/anything"));
    }

    #[test]
    fn robots_agent_group_fallback_star() {
        let txt = "User-agent: *\nDisallow: /\n\nUser-agent: lorechron\nDisallow: /private\n";
        let r = Robots::parse(txt, UA);
        assert!(r.allowed("/public"));
        assert!(!r.allowed("/private/x"));
        let other = Robots::parse(txt, "Other/1.0");
        assert!(!other.allowed("/public"));
        assert!(Robots::allow_all().allowed("/x"));
        assert!(!Robots::deny_all().allowed("/x"));
    }

    #[test]
    fn robots_crawl_delay() {
        let r = Robots::parse("User-agent: *\nCrawl-delay: 7.5\nDisallow: /x # c\n", UA);
        assert_eq!(r.crawl_delay, Some(Duration::from_millis(7500)));
        assert!(!r.allowed("/x"));
    }
}
