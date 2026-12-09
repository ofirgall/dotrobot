//! A Claude `settings.json` edited in place: one `enabledPlugins` entry set or removed, every
//! other byte left as it was (the file is the user's, often a link into their dotfiles repo).
//!
//! The scanner below only locates the members of the root object and of `enabledPlugins`; it
//! accepts strict JSON (what Claude writes), and anything else is an error, never a rewrite.

use std::ops::Range;

/// One member of an object: where its key starts and where its value starts and ends.
struct Member {
    key: String,
    key_start: usize,
    value: Range<usize>,
}

/// An object: the offsets of `{` and `}` and its members.
struct Object {
    open: usize,
    close: usize,
    members: Vec<Member>,
}

struct Scanner<'a> {
    text: &'a [u8],
    at: usize,
}

type Res<T> = Result<T, String>;

impl Scanner<'_> {
    fn ws(&mut self) {
        while self.text.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn string(&mut self) -> Res<String> {
        let start = self.at;
        if self.text.get(self.at) != Some(&b'"') {
            return Err(format!("expected a string at byte {start}"));
        }
        self.at += 1;
        while let Some(&c) = self.text.get(self.at) {
            match c {
                b'\\' => self.at += 2,
                b'"' => {
                    self.at += 1;
                    let raw = std::str::from_utf8(&self.text[start..self.at])
                        .map_err(|e| e.to_string())?;
                    return serde_json::from_str(raw).map_err(|e| e.to_string());
                }
                _ => self.at += 1,
            }
        }
        Err("unterminated string".into())
    }

    /// Skip one value; returns its span. Objects met on the way are not recorded.
    fn skip_value(&mut self) -> Res<Range<usize>> {
        self.ws();
        let start = self.at;
        match self.text.get(self.at) {
            Some(b'{') => {
                self.object()?;
            }
            Some(b'[') => {
                self.at += 1;
                self.ws();
                if self.text.get(self.at) == Some(&b']') {
                    self.at += 1;
                } else {
                    loop {
                        self.skip_value()?;
                        self.ws();
                        match self.text.get(self.at) {
                            Some(b',') => self.at += 1,
                            Some(b']') => {
                                self.at += 1;
                                break;
                            }
                            _ => return Err(format!("expected , or ] at byte {}", self.at)),
                        }
                    }
                }
            }
            Some(b'"') => {
                self.string()?;
            }
            Some(_) => {
                while self
                    .text
                    .get(self.at)
                    .is_some_and(|c| !matches!(c, b',' | b'}' | b']') && !c.is_ascii_whitespace())
                {
                    self.at += 1;
                }
                if self.at == start {
                    return Err(format!("expected a value at byte {start}"));
                }
            }
            None => return Err("unexpected end of file".into()),
        }
        Ok(start..self.at)
    }

    fn object(&mut self) -> Res<Object> {
        self.ws();
        let open = self.at;
        if self.text.get(self.at) != Some(&b'{') {
            return Err(format!("expected an object at byte {open}"));
        }
        self.at += 1;
        let mut members = Vec::new();
        self.ws();
        if self.text.get(self.at) == Some(&b'}') {
            self.at += 1;
            return Ok(Object {
                open,
                close: self.at - 1,
                members,
            });
        }
        loop {
            self.ws();
            let key_start = self.at;
            let key = self.string()?;
            self.ws();
            if self.text.get(self.at) != Some(&b':') {
                return Err(format!("expected : at byte {}", self.at));
            }
            self.at += 1;
            let value = self.skip_value()?;
            members.push(Member {
                key,
                key_start,
                value,
            });
            self.ws();
            match self.text.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Object {
                        open,
                        close: self.at - 1,
                        members,
                    });
                }
                _ => return Err(format!("expected , or }} at byte {}", self.at)),
            }
        }
    }
}

fn scan_root(text: &str) -> Res<Object> {
    let mut s = Scanner {
        text: text.as_bytes(),
        at: 0,
    };
    let root = s.object()?;
    s.ws();
    if s.at != text.len() {
        return Err(format!("unexpected content at byte {}", s.at));
    }
    Ok(root)
}

/// The whitespace run right before `at`.
fn ws_before(text: &str, at: usize) -> &str {
    let head = &text[..at];
    &head[head
        .trim_end_matches(|c: char| c.is_ascii_whitespace())
        .len()..]
}

fn entry(key: &str, value: bool) -> String {
    format!(
        "{}: {value}",
        serde_json::to_string(key).unwrap_or_default()
    )
}

/// Insert member text after the last member of `obj` (which has at least one), laid out like
/// that member.
fn append_member(text: &mut String, obj: &Object, member: &str) {
    let last = obj.members.last().expect("a member");
    let ws = ws_before(text, last.key_start).to_string();
    let at = last.value.end;
    text.insert_str(at, &format!(",{ws}{member}"));
}

/// The text `text` with `enabledPlugins.<key>` set to `value`, or removed when `value` is
/// `None`. `text` is returned unchanged when the entry already is that.
pub fn set_enabled(text: &str, key: &str, value: Option<bool>) -> Res<String> {
    if text.trim().is_empty() {
        return Ok(match value {
            Some(v) => format!(
                "{{\n  \"enabledPlugins\": {{\n    {}\n  }}\n}}\n",
                entry(key, v)
            ),
            None => text.to_string(),
        });
    }
    let root = scan_root(text)?;
    let mut out = text.to_string();
    let Some(ep) = root.members.iter().find(|m| m.key == "enabledPlugins") else {
        let Some(v) = value else {
            return Ok(out);
        };
        match root.members.last() {
            None => {
                out.replace_range(
                    root.open..=root.close,
                    &format!(
                        "{{\n  \"enabledPlugins\": {{\n    {}\n  }}\n}}",
                        entry(key, v)
                    ),
                );
            }
            Some(last) => {
                let ws = ws_before(text, last.key_start);
                let member = if ws.contains('\n') {
                    let indent = &ws[ws.rfind('\n').unwrap_or(0) + 1..];
                    format!("\"enabledPlugins\": {{{ws}{indent}{}{ws}}}", entry(key, v))
                } else {
                    format!("\"enabledPlugins\": {{ {} }}", entry(key, v))
                };
                append_member(&mut out, &root, &member);
            }
        }
        return Ok(out);
    };
    let obj = {
        let mut s = Scanner {
            text: text.as_bytes(),
            at: ep.value.start,
        };
        s.object()
            .map_err(|_| "`enabledPlugins` is not an object".to_string())?
    };
    let found = obj.members.iter().position(|m| m.key == key);
    match (found, value) {
        (Some(i), Some(v)) => {
            let span = obj.members[i].value.clone();
            if text[span.clone()] != v.to_string() {
                out.replace_range(span, &v.to_string());
            }
        }
        (Some(i), None) => {
            let m = &obj.members;
            if m.len() == 1 {
                out.replace_range(obj.open + 1..obj.close, "");
            } else if i > 0 {
                out.replace_range(m[i - 1].value.end..m[i].value.end, "");
            } else {
                out.replace_range(m[0].key_start..m[1].key_start, "");
            }
        }
        (None, None) => {}
        (None, Some(v)) => {
            if obj.members.is_empty() {
                // Lay the entry out one level inside the line `enabledPlugins` starts on.
                let line_start = text[..ep.key_start].rfind('\n').map_or(0, |n| n + 1);
                let indent: String = text[line_start..ep.key_start]
                    .chars()
                    .take_while(|c| c.is_ascii_whitespace())
                    .collect();
                let unit = if indent.starts_with('\t') { "\t" } else { "  " };
                out.replace_range(
                    obj.open..=obj.close,
                    &format!("{{\n{indent}{unit}{}\n{indent}}}", entry(key, v)),
                );
            } else {
                append_member(&mut out, &obj, &entry(key, v));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: &str = "p@m";

    fn set(text: &str) -> String {
        set_enabled(text, K, Some(true)).unwrap()
    }

    #[test]
    fn appends_one_line_to_a_multiline_object() {
        let text = "{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {\n    \"a@b\": true\n  },\n  \"x\": [1, 2]\n}\n";
        let got = set(text);
        assert_eq!(
            got,
            "{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {\n    \"a@b\": true,\n    \"p@m\": true\n  },\n  \"x\": [1, 2]\n}\n"
        );
    }

    #[test]
    fn creates_the_object_after_the_last_member() {
        let got = set("{\n\t\"model\": \"opus\"\n}\n");
        assert_eq!(
            got,
            "{\n\t\"model\": \"opus\",\n\t\"enabledPlugins\": {\n\t\t\"p@m\": true\n\t}\n}\n"
        );
    }

    #[test]
    fn fills_an_empty_object_and_an_empty_file() {
        assert_eq!(
            set("{\n  \"enabledPlugins\": {}\n}\n"),
            "{\n  \"enabledPlugins\": {\n    \"p@m\": true\n  }\n}\n"
        );
        assert_eq!(
            set("{}"),
            "{\n  \"enabledPlugins\": {\n    \"p@m\": true\n  }\n}"
        );
        assert_eq!(
            set(""),
            "{\n  \"enabledPlugins\": {\n    \"p@m\": true\n  }\n}\n"
        );
    }

    #[test]
    fn single_line_files_stay_on_one_line() {
        assert_eq!(
            set("{ \"enabledPlugins\": { \"a@b\": true } }"),
            "{ \"enabledPlugins\": { \"a@b\": true, \"p@m\": true } }"
        );
    }

    #[test]
    fn replaces_a_value_and_leaves_an_equal_one() {
        let text = "{\n  \"enabledPlugins\": {\n    \"p@m\": false,\n    \"a@b\": true\n  }\n}\n";
        assert_eq!(
            set(text),
            "{\n  \"enabledPlugins\": {\n    \"p@m\": true,\n    \"a@b\": true\n  }\n}\n"
        );
        let same = "{\n  \"enabledPlugins\": {\n    \"p@m\": true\n  }\n}\n";
        assert_eq!(set(same), same);
    }

    #[test]
    fn removes_first_middle_last_and_only_entries() {
        let mk = |inner: &str| format!("{{\n  \"enabledPlugins\": {{\n{inner}\n  }}\n}}\n");
        let rm = |t: &str| set_enabled(t, K, None).unwrap();
        let a = "    \"a@b\": true";
        let p = "    \"p@m\": true";
        let c = "    \"c@d\": false";
        assert_eq!(
            rm(&mk(&format!("{p},\n{a},\n{c}"))),
            mk(&format!("{a},\n{c}"))
        );
        assert_eq!(
            rm(&mk(&format!("{a},\n{p},\n{c}"))),
            mk(&format!("{a},\n{c}"))
        );
        assert_eq!(
            rm(&mk(&format!("{a},\n{c},\n{p}"))),
            mk(&format!("{a},\n{c}"))
        );
        assert_eq!(rm(&mk(p)), "{\n  \"enabledPlugins\": {}\n}\n");
        let without = mk(a);
        assert_eq!(rm(&without), without);
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        assert!(set_enabled("{ // c\n}", K, Some(true)).is_err());
        assert!(set_enabled("[]", K, Some(true)).is_err());
        assert!(set_enabled("{\"enabledPlugins\": []}", K, Some(true)).is_err());
    }
}
