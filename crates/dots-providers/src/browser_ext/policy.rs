//! The shared policy document of a browser: the one dots-owned file (or registry key) that
//! lists every force-installed extension, edited in place so policies dots does not own survive.
//!
//! The document is a JSON value whatever its storage: a `dots.json` in a Chromium policy
//! directory, an XML property list in macOS managed preferences (Chromium family), or Firefox's
//! `policies.json`. Adding and removing an extension only touches the entries of that
//! extension; a document left with nothing in it is deleted by the caller.

use serde_json::{Map, Value, json};

use super::browsers::is_chromium;

/// The forcelist entry: `<id>;<update url>`.
fn entry(id: &str, url: &str) -> String {
    format!("{id};{url}")
}

fn is_entry_of(item: &Value, id: &str) -> bool {
    item.as_str()
        .is_some_and(|s| s.split(';').next() == Some(id))
}

/// The object the policies live in: the document itself (Chromium) or `policies` (Firefox).
fn root<'a>(browser: &str, doc: &'a mut Value) -> &'a mut Map<String, Value> {
    if !doc.is_object() {
        *doc = json!({});
    }
    let obj = doc.as_object_mut().expect("object");
    if is_chromium(browser) {
        obj
    } else {
        let p = obj.entry("policies").or_insert_with(|| json!({}));
        if !p.is_object() {
            *p = json!({});
        }
        p.as_object_mut().expect("object")
    }
}

fn root_ref<'a>(browser: &str, doc: &'a Value) -> Option<&'a Map<String, Value>> {
    if is_chromium(browser) {
        doc.as_object()
    } else {
        doc.get("policies")?.as_object()
    }
}

/// The `3rdparty` branch the managed settings of an extension go to.
fn managed_path(browser: &str) -> (&'static str, &'static str) {
    if is_chromium(browser) {
        ("3rdparty", "extensions")
    } else {
        ("3rdparty", "Extensions")
    }
}

/// Add (or refresh) `id` as a force-installed extension, with its managed settings.
pub fn add(browser: &str, doc: &mut Value, id: &str, url: &str, managed: Option<&Value>) {
    let r = root(browser, doc);
    if is_chromium(browser) {
        let list = r
            .entry("ExtensionInstallForcelist")
            .or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        let items = list.as_array_mut().expect("array");
        let new = Value::String(entry(id, url));
        match items.iter().position(|i| is_entry_of(i, id)) {
            Some(i) => items[i] = new,
            None => items.push(new),
        }
    } else {
        let settings = r.entry("ExtensionSettings").or_insert_with(|| json!({}));
        if !settings.is_object() {
            *settings = json!({});
        }
        settings.as_object_mut().expect("object").insert(
            id.to_string(),
            json!({ "installation_mode": "normal_installed", "install_url": url }),
        );
    }
    let (a, b) = managed_path(browser);
    if let Some(m) = managed {
        let third = r.entry(a).or_insert_with(|| json!({}));
        if !third.is_object() {
            *third = json!({});
        }
        let ext = third
            .as_object_mut()
            .expect("object")
            .entry(b)
            .or_insert_with(|| json!({}));
        if !ext.is_object() {
            *ext = json!({});
        }
        ext.as_object_mut()
            .expect("object")
            .insert(id.to_string(), m.clone());
    }
}

/// Is `id` force-installed by this document?
pub fn has(browser: &str, doc: &Value, id: &str) -> bool {
    let Some(r) = root_ref(browser, doc) else {
        return false;
    };
    if is_chromium(browser) {
        r.get("ExtensionInstallForcelist")
            .and_then(Value::as_array)
            .is_some_and(|l| l.iter().any(|i| is_entry_of(i, id)))
    } else {
        r.get("ExtensionSettings")
            .and_then(Value::as_object)
            .is_some_and(|s| s.contains_key(id))
    }
}

/// Remove `id` and, with `managed`, its managed settings. Containers left empty are dropped.
pub fn remove(browser: &str, doc: &mut Value, id: &str, managed: bool) {
    if root_ref(browser, doc).is_none() {
        return;
    }
    let r = root(browser, doc);
    if is_chromium(browser) {
        if let Some(l) = r
            .get_mut("ExtensionInstallForcelist")
            .and_then(Value::as_array_mut)
        {
            l.retain(|i| !is_entry_of(i, id));
        }
        drop_empty(r, "ExtensionInstallForcelist");
    } else {
        if let Some(s) = r
            .get_mut("ExtensionSettings")
            .and_then(Value::as_object_mut)
        {
            s.remove(id);
        }
        drop_empty(r, "ExtensionSettings");
    }
    if managed {
        let (a, b) = managed_path(browser);
        if let Some(third) = r.get_mut(a).and_then(Value::as_object_mut) {
            if let Some(ext) = third.get_mut(b).and_then(Value::as_object_mut) {
                ext.remove(id);
            }
            drop_empty(third, b);
        }
        drop_empty(r, a);
    }
    if !is_chromium(browser)
        && let Some(o) = doc.as_object_mut()
    {
        drop_empty(o, "policies");
    }
}

fn drop_empty(map: &mut Map<String, Value>, key: &str) {
    let empty = match map.get(key) {
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::Object(o)) => o.is_empty(),
        _ => false,
    };
    if empty {
        map.remove(key);
    }
}

/// Does the document hold nothing at all (so the file can go)?
pub fn is_empty(doc: &Value) -> bool {
    doc.is_null() || doc.as_object().is_some_and(Map::is_empty)
}

// ------------------------------------------------------------------------------------- plist

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn unesc(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn write_node(v: &Value, depth: usize, out: &mut String) {
    let pad = "\t".repeat(depth);
    match v {
        Value::Object(o) => {
            out.push_str(&format!("{pad}<dict>\n"));
            for (k, x) in o {
                out.push_str(&format!("{pad}\t<key>{}</key>\n", esc(k)));
                write_node(x, depth + 1, out);
            }
            out.push_str(&format!("{pad}</dict>\n"));
        }
        Value::Array(a) => {
            out.push_str(&format!("{pad}<array>\n"));
            for x in a {
                write_node(x, depth + 1, out);
            }
            out.push_str(&format!("{pad}</array>\n"));
        }
        Value::String(s) => out.push_str(&format!("{pad}<string>{}</string>\n", esc(s))),
        Value::Bool(b) => out.push_str(&format!("{pad}<{b}/>\n")),
        Value::Number(n) if n.is_f64() => out.push_str(&format!("{pad}<real>{n}</real>\n")),
        Value::Number(n) => out.push_str(&format!("{pad}<integer>{n}</integer>\n")),
        Value::Null => out.push_str(&format!("{pad}<string></string>\n")),
    }
}

/// An XML property list whose top level is the dictionary `v`.
pub fn to_plist(v: &Value) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n",
    );
    write_node(v, 0, &mut out);
    out.push_str("</plist>\n");
    out
}

/// Parse an XML property list. Binary plists and data/date values are an error (dots will not
/// rewrite a file it cannot read back faithfully).
pub fn from_plist(text: &str) -> Result<Value, String> {
    if text.starts_with("bplist") {
        return Err("it is a binary property list (convert it with `plutil -convert xml1`)".into());
    }
    let mut toks = Tokens::new(text);
    toks.skip_to("<plist")?;
    toks.next_tag()?; // `<plist ...>`
    let v = parse_value(&mut toks)?;
    Ok(v)
}

struct Tokens<'a> {
    rest: &'a str,
}

impl<'a> Tokens<'a> {
    fn new(s: &'a str) -> Self {
        Tokens { rest: s }
    }

    fn skip_to(&mut self, marker: &str) -> Result<(), String> {
        match self.rest.find(marker) {
            Some(i) => {
                self.rest = &self.rest[i..];
                Ok(())
            }
            None => Err(format!("no `{marker}` in the file")),
        }
    }

    /// The next tag, without the angle brackets (`dict`, `/dict`, `true/`).
    fn next_tag(&mut self) -> Result<&'a str, String> {
        loop {
            let i = self.rest.find('<').ok_or("unexpected end of the plist")?;
            let rest = &self.rest[i + 1..];
            let j = rest.find('>').ok_or("unterminated tag")?;
            let tag = &rest[..j];
            self.rest = &rest[j + 1..];
            // Comments and processing instructions carry no value.
            if tag.starts_with('!') || tag.starts_with('?') {
                continue;
            }
            return Ok(tag);
        }
    }

    /// Text up to the closing tag `</name>`.
    fn text_until(&mut self, name: &str) -> Result<String, String> {
        let close = format!("</{name}>");
        let i = self.rest.find(&close).ok_or(format!("no `{close}`"))?;
        let t = unesc(&self.rest[..i]);
        self.rest = &self.rest[i + close.len()..];
        Ok(t)
    }
}

fn parse_value(t: &mut Tokens) -> Result<Value, String> {
    let tag = t.next_tag()?;
    let name = tag.trim_end_matches('/').trim();
    let selfclosed = tag.ends_with('/');
    match name {
        "dict" => {
            let mut map = Map::new();
            if selfclosed {
                return Ok(Value::Object(map));
            }
            loop {
                let k = t.next_tag()?;
                if k == "/dict" {
                    break;
                }
                if k != "key" {
                    return Err(format!("expected a key, found <{k}>"));
                }
                let key = t.text_until("key")?;
                map.insert(key, parse_value(t)?);
            }
            Ok(Value::Object(map))
        }
        "array" => {
            let mut items = Vec::new();
            if selfclosed {
                return Ok(Value::Array(items));
            }
            loop {
                // Peek for the closing tag.
                if t.rest.trim_start().starts_with("</array>") {
                    t.next_tag()?;
                    break;
                }
                items.push(parse_value(t)?);
            }
            Ok(Value::Array(items))
        }
        "string" if selfclosed => Ok(Value::String(String::new())),
        "string" => Ok(Value::String(t.text_until("string")?)),
        "true" => Ok(Value::Bool(true)),
        "false" => Ok(Value::Bool(false)),
        "integer" => {
            let s = t.text_until("integer")?;
            s.trim()
                .parse::<i64>()
                .map(|n| json!(n))
                .map_err(|_| format!("`{s}` is not an integer"))
        }
        "real" => {
            let s = t.text_until("real")?;
            s.trim()
                .parse::<f64>()
                .map(|n| json!(n))
                .map_err(|_| format!("`{s}` is not a number"))
        }
        other => Err(format!("unsupported plist value <{other}>")),
    }
}

// ---------------------------------------------------------------------------------- registry

/// The `(name, data)` rows of `reg query <key>` (`    name    REG_SZ    data`).
pub fn reg_values(out: &str) -> Vec<(String, String)> {
    out.lines()
        .filter(|l| l.starts_with("    "))
        .filter_map(|l| {
            let l = l.trim();
            let i = l.find("    REG_")?;
            let name = l[..i].trim().to_string();
            let rest = l[i..].trim_start();
            let data = rest
                .split_once("    ")
                .map_or("", |(_, d)| d)
                .trim()
                .to_string();
            Some((name, data))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_round_trips() {
        let v = json!({
            "ExtensionInstallForcelist": ["a;https://x/?a=1&b=2"],
            "3rdparty": { "extensions": { "a": { "n": 3, "on": true, "s": "<>" } } },
            "Empty": [],
        });
        assert_eq!(from_plist(&to_plist(&v)).unwrap(), v);
    }

    #[test]
    fn binary_plist_is_refused() {
        assert!(from_plist("bplist00....").is_err());
    }

    #[test]
    fn add_then_remove_leaves_foreign_policies() {
        let mut doc = json!({ "HomepageLocation": "https://example.com" });
        add(
            "chrome",
            &mut doc,
            "aaa",
            "https://u",
            Some(&json!({"k": 1})),
        );
        add("chrome", &mut doc, "bbb", "https://u", None);
        assert!(has("chrome", &doc, "aaa") && has("chrome", &doc, "bbb"));
        remove("chrome", &mut doc, "aaa", true);
        remove("chrome", &mut doc, "bbb", false);
        assert_eq!(doc, json!({ "HomepageLocation": "https://example.com" }));
    }

    #[test]
    fn firefox_policy_lives_under_policies() {
        let mut doc = json!({});
        add("firefox", &mut doc, "{g}", "https://x.xpi", None);
        assert_eq!(
            doc["policies"]["ExtensionSettings"]["{g}"]["installation_mode"],
            "normal_installed"
        );
        remove("firefox", &mut doc, "{g}", false);
        assert!(is_empty(&doc));
    }

    #[test]
    fn reg_query_rows() {
        let out = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\X\r\n    1    REG_SZ    abc;https://u\r\n    2    REG_SZ    def;https://u\r\n";
        let rows = reg_values(&out.replace("\r\n", "\n"));
        assert_eq!(
            rows,
            vec![
                ("1".into(), "abc;https://u".into()),
                ("2".into(), "def;https://u".into())
            ]
        );
    }
}
