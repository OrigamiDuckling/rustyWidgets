//! Rainmeter Substitute applies to display strings, including formatted numeric measures.
use anyhow::{Context, Result, ensure};
use regex::{Regex, RegexBuilder};
use std::rc::Rc;
const LIMIT: usize = 16_384;
#[derive(Clone, Default)]
pub struct Substitutions(Option<Rc<Compiled>>);
struct Compiled {
    spec: String,
    regex: bool,
    rules: Vec<(Regex, String)>,
}
impl Substitutions {
    pub fn compile(&self, spec: &str, regex: bool) -> Result<Self> {
        if spec.is_empty() {
            return Ok(Self::default());
        }
        if self
            .0
            .as_ref()
            .is_some_and(|c| c.spec == spec && c.regex == regex)
        {
            return Ok(self.clone());
        }
        // INI reading may have removed the two outer quotes, e.g. a":"b","c":"d.
        let mut rules = Vec::new();
        let mut rest = spec.trim();
        let quote = if rest.contains("':'") && !rest.contains("\":\"") {
            "'"
        } else {
            "\""
        };
        let separator = format!("{quote}:{quote}");
        rest = rest.strip_prefix(quote).unwrap_or(rest);
        while !rest.is_empty() {
            ensure!(rules.len() < 128, "Too many substitutions");
            let (pattern, tail) = rest
                .split_once(&separator)
                .context("Expected quoted Substitute pair")?;
            let (replacement, next) = tail.split_once(quote).unwrap_or((tail, ""));
            let pattern = if pattern.is_empty() {
                "^$".to_string()
            } else if regex {
                pattern.to_owned()
            } else {
                regex::escape(pattern)
            };
            let re = RegexBuilder::new(&pattern)
                .size_limit(512 * 1024)
                .dfa_size_limit(256 * 1024)
                .build()
                .context("Unsupported Substitute regex")?;
            rules.push((re, replacement.to_owned()));
            if next.trim().is_empty() {
                break;
            }
            rest = next
                .trim_start()
                .strip_prefix(',')
                .context("Expected Substitute separator")?
                .trim_start()
                .strip_prefix(quote)
                .context("Expected Substitute pattern")?;
        }
        Ok(Self(Some(Rc::new(Compiled {
            spec: spec.to_owned(),
            regex,
            rules,
        }))))
    }
    pub fn apply(&self, mut text: String) -> String {
        let Some(c) = &self.0 else { return text };
        for (re, replace) in &c.rules {
            let mut out = String::new();
            let mut end = 0;
            for caps in re.captures_iter(&text) {
                let full = caps.get(0).expect("regex always includes its whole match");
                out.push_str(&text[end..full.start()]);
                if c.regex {
                    let mut chars = replace.chars().peekable();
                    while let Some(ch) = chars.next() {
                        if ch == '\\' && chars.peek().is_some_and(char::is_ascii_digit) {
                            let index = chars.next().unwrap() as usize - '0' as usize;
                            if let Some(part) = caps.get(index) {
                                out.push_str(part.as_str())
                            }
                        } else {
                            out.push(ch)
                        }
                        if out.len() > LIMIT {
                            return "[Substitute limit]".into();
                        }
                    }
                } else {
                    out.push_str(replace)
                }
                if out.len() > LIMIT {
                    return "[Substitute limit]".into();
                }
                end = full.end();
            }
            if end > 0 || !out.is_empty() {
                out.push_str(&text[end..]);
                if out.len() > LIMIT {
                    return "[Substitute limit]".into();
                }
                text = out
            }
        }
        text
    }
}
#[test]
fn literal_and_capture_rules() {
    let none = Substitutions::default();
    let rule = none
        .compile(r#""May":"Mayxxxx","June":"Junexxx""#, false)
        .unwrap();
    assert_eq!(rule.apply("May".into()), "Mayxxxx");
    let rule = none.compile(r#"^(.)(.)$":"\2\1"#, true).unwrap();
    assert_eq!(rule.apply("31".into()), "13");
    assert_eq!(rule.apply("ÖÄ".into()), "ÄÖ");
    assert!(none.compile(r#"[":"\1"#, true).is_err());
}
