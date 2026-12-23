//! Just enough SNBT: slicing values out of the compounds the game writes, and quoting strings.
//! Values stay text, so a villager's saved data goes into a head and back untouched.

/// A string as an SNBT double-quoted string.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The end of the value starting at byte `i` (after any spaces).
fn value_end(s: &str, mut i: usize) -> Option<usize> {
    let b = s.as_bytes();
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    match *b.get(i)? {
        q @ (b'"' | b'\'') => {
            i += 1;
            while i < b.len() {
                match b[i] {
                    b'\\' => i += 2,
                    c if c == q => return Some(i + 1),
                    _ => i += 1,
                }
            }
            None
        }
        b'{' | b'[' => {
            let mut depth = 0usize;
            while i < b.len() {
                match b[i] {
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(i + 1);
                        }
                    }
                    q @ (b'"' | b'\'') => {
                        i = value_end(s, i)?;
                        let _ = q;
                        continue;
                    }
                    _ => {}
                }
                i += 1;
            }
            None
        }
        _ => {
            while i < b.len() && !matches!(b[i], b',' | b'}' | b']') {
                i += 1;
            }
            (i > start).then_some(i)
        }
    }
}

/// The `key: value` pairs of a compound, values as the text they were written in.
pub fn entries(s: &str) -> Option<Vec<(String, &str)>> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.first() != Some(&b'{') {
        return None;
    }
    let mut out = Vec::new();
    let mut i = 1;
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {
            i += 1;
        }
        match *b.get(i)? {
            b'}' => return Some(out),
            b'"' | b'\'' => {
                let end = value_end(s, i)?;
                let key = unquote(&s[i..end]);
                i = end;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                if b.get(i) != Some(&b':') {
                    return None;
                }
                i += 1;
                let end = value_end(s, i)?;
                out.push((key, s[i..end].trim()));
                i = end;
            }
            _ => {
                // A bare key. The game's canonical item text leaves `minecraft:custom_data`
                // unquoted, so the key ends at the last colon of the run of key characters
                // (values there are quoted or numbers, never bare words).
                let start = i;
                let mut colon = None;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'-' | b'.' | b'+' | b':')) {
                    if b[i] == b':' {
                        colon = Some(i);
                    }
                    i += 1;
                }
                let colon = colon?;
                let key = s[start..colon].trim().to_owned();
                i = colon + 1;
                let end = value_end(s, i)?;
                out.push((key, s[i..end].trim()));
                i = end;
            }
        }
    }
}

/// The items of a list.
pub fn items(s: &str) -> Option<Vec<&str>> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.first() != Some(&b'[') {
        return None;
    }
    let mut out = Vec::new();
    let mut i = 1;
    // `[I;1,2]` style arrays: skip the type prefix.
    if matches!(b.get(1), Some(b'I' | b'B' | b'L')) && b.get(2) == Some(&b';') {
        i = 3;
    }
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {
            i += 1;
        }
        if *b.get(i)? == b']' {
            return Some(out);
        }
        let end = value_end(s, i)?;
        out.push(s[i..end].trim());
        i = end;
    }
}

/// A compound's value at `key`.
pub fn get<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    entries(s)?.into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// The value at a path of compound keys.
pub fn path<'a>(s: &'a str, keys: &[&str]) -> Option<&'a str> {
    let mut at = s;
    for key in keys {
        at = get(at, key)?;
    }
    Some(at)
}

/// A string value's text; other values as written.
pub fn unquote(v: &str) -> String {
    let v = v.trim();
    let b = v.as_bytes();
    if b.len() >= 2 && matches!(b[0], b'"' | b'\'') && b[b.len() - 1] == b[0] {
        let mut out = String::new();
        let mut chars = v[1..v.len() - 1].chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(c) => out.push(c),
                    None => {}
                }
            } else {
                out.push(c);
            }
        }
        out
    } else {
        v.to_owned()
    }
}

/// A number value (`3b`, `20s`, `1.5f`, `4`).
pub fn number(v: &str) -> Option<f64> {
    let v = v.trim();
    let v = v.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    v.parse().ok()
}

/// A boolean-ish value: `1b`, `true`.
pub fn flag(v: &str) -> bool {
    let v = v.trim();
    v == "true" || number(v).is_some_and(|n| n != 0.0)
}

/// The plain text of a text component given as SNBT: a string, `{text:"…"}`, or a list.
pub fn plain(v: &str) -> String {
    let v = v.trim();
    if v.starts_with('{') {
        let mut out = get(v, "text").map(unquote).unwrap_or_default();
        if let Some(extra) = get(v, "extra").and_then(items) {
            out.extend(extra.into_iter().map(plain));
        }
        out
    } else if v.starts_with('[') {
        items(v).unwrap_or_default().into_iter().map(plain).collect()
    } else {
        let s = unquote(v);
        // A string component may itself be JSON.
        if s.starts_with('{')
            && let Ok(json) = serde_json::from_str::<serde_json::Value>(&s)
        {
            return json["text"].as_str().unwrap_or("").to_owned();
        }
        s
    }
}

/// A value with every compound key quoted the way SNBT parsers expect, whatever form it was in.
pub fn normalize(v: &str) -> Option<String> {
    let v = v.trim();
    if v.starts_with('{') {
        let mut out = String::from("{");
        for (i, (k, value)) in entries(v)?.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&key(&k));
            out.push(':');
            out.push_str(&normalize(value)?);
        }
        out.push('}');
        Some(out)
    } else if v.starts_with('[') && !matches!(v.as_bytes().get(1), Some(b'I' | b'B' | b'L')) {
        let parts: Option<Vec<String>> = items(v)?.into_iter().map(normalize).collect();
        Some(format!("[{}]", parts?.join(",")))
    } else {
        Some(v.to_owned())
    }
}

/// A compound key as SNBT writes it: bare when it can be, quoted otherwise.
pub fn key(k: &str) -> String {
    if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+')) {
        k.to_owned()
    } else {
        quote(k)
    }
}

/// A compound with `value` put at `path` (an existing entry replaced, a missing last one added);
/// `None` value removes the entry. `None` result when a step of the path is not a compound.
pub fn set_path(compound: &str, path: &[&str], value: Option<&str>) -> Option<String> {
    let (first, rest) = path.split_first()?;
    let mut list = entries(compound)?;
    let at = list.iter().position(|(k, _)| k == first);
    let new: Option<String> = if rest.is_empty() {
        value.map(str::to_owned)
    } else {
        let inner = list.get(at?)?.1;
        Some(set_path(inner, rest, value)?)
    };
    let mut out = String::from("{");
    let mut first_entry = true;
    let mut put = |k: &str, v: &str| {
        if !first_entry {
            out.push(',');
        }
        first_entry = false;
        out.push_str(&key(k));
        out.push(':');
        out.push_str(v);
    };
    let mut done = false;
    for (i, (k, v)) in list.drain(..).enumerate() {
        if Some(i) == at {
            done = true;
            if let Some(new) = &new {
                put(&k, new);
            }
        } else {
            put(&k, v);
        }
    }
    if !done && let Some(new) = &new {
        put(first, new);
    }
    out.push('}');
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_nested_values() {
        let s = r#"{a:1b,"b:c":{d:'x,}',e:[1,2,{f:"]"}]},g:"q\"q"}"#;
        assert_eq!(get(s, "a"), Some("1b"));
        assert_eq!(path(s, &["b:c", "d"]), Some("'x,}'"));
        assert_eq!(items(get(s, "b:c").and_then(|v| get(v, "e")).unwrap()).unwrap().len(), 3);
        assert_eq!(unquote(get(s, "g").unwrap()), "q\"q");
        assert_eq!(number("20s"), Some(20.0));
        assert!(flag("1b") && !flag("0b"));
    }

    #[test]
    fn reads_the_games_canonical_item_text() {
        let s = r#"{components:{minecraft:custom_data:{clickvillagers:{nonce:"a-1",uuid:"x:y"}},minecraft:lore:["a"]},count:1,id:"minecraft:player_head"}"#;
        assert_eq!(unquote(get(s, "id").unwrap()), "minecraft:player_head");
        assert_eq!(number(get(s, "count").unwrap()), Some(1.0));
        let cv = path(s, &["components", "minecraft:custom_data", "clickvillagers"]).unwrap();
        assert_eq!(unquote(get(cv, "nonce").unwrap()), "a-1");
        assert_eq!(unquote(get(cv, "uuid").unwrap()), "x:y");
    }

    #[test]
    fn normalizes_bare_colon_keys() {
        let s = "{a:{minecraft:home:{pos:[I;1,2,3],n:1b},b:[{minecraft:x:\"y\"}]}}";
        assert_eq!(
            normalize(s).unwrap(),
            "{a:{\"minecraft:home\":{pos:[I;1,2,3],n:1b},b:[{\"minecraft:x\":\"y\"}]}}"
        );
    }

    #[test]
    fn sets_and_removes_paths() {
        let s = "{a:1b,v:{type:\"x\",level:2},o:{r:[1]}}";
        let t = set_path(s, &["v", "type"], Some("\"y\"")).unwrap();
        assert_eq!(path(&t, &["v", "type"]), Some("\"y\""));
        assert_eq!(path(&t, &["v", "level"]), Some("2"));
        let t = set_path(&t, &["o"], None).unwrap();
        assert!(get(&t, "o").is_none() && get(&t, "a") == Some("1b"));
        let t = set_path(&t, &["n"], Some("5")).unwrap();
        assert_eq!(get(&t, "n"), Some("5"));
    }

    #[test]
    fn quote_round_trips() {
        let q = quote("Bob's \"villager\"\\");
        assert_eq!(unquote(&q), "Bob's \"villager\"\\");
    }

    #[test]
    fn plain_text_of_components() {
        assert_eq!(plain("\"Hi\""), "Hi");
        assert_eq!(plain("{text:\"A\",extra:[\"B\",{text:\"C\"}]}"), "ABC");
        assert_eq!(plain("'{\"text\":\"J\"}'"), "J");
    }
}
