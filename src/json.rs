//! Reading JSON, as much as the window manager's messages need.

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Option<Json> {
        let mut it = text.chars().peekable();
        let v = value(&mut it, 0)?;
        space(&mut it);
        it.next().is_none().then_some(v)
    }
    pub fn get(&self, key: &str) -> Option<&Json> {
        if let Json::Map(m) = self { m.iter().find(|e| e.0 == key).map(|e| &e.1) } else { None }
    }
    pub fn str(&self) -> Option<&str> {
        if let Json::Str(s) = self { Some(s) } else { None }
    }
    pub fn num(&self) -> Option<f64> {
        if let Json::Num(n) = self { Some(*n) } else { None }
    }
    pub fn is(&self, key: &str) -> bool {
        self.get(key) == Some(&Json::Bool(true))
    }
    pub fn text(&self, key: &str) -> Option<String> {
        self.get(key).and_then(Json::str).map(String::from)
    }
    pub fn list(&self) -> &[Json] {
        if let Json::List(l) = self { l } else { &[] }
    }
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

fn space(it: &mut Chars) {
    while it.next_if(|c| c.is_ascii_whitespace()).is_some() {}
}

fn value(it: &mut Chars, depth: usize) -> Option<Json> {
    if depth > 32 {
        return None;
    }
    space(it);
    match it.next()? {
        '"' => string(it).map(Json::Str),
        '[' => {
            let mut l = vec![];
            space(it);
            if it.next_if_eq(&']').is_some() {
                return Some(Json::List(l));
            }
            loop {
                l.push(value(it, depth + 1)?);
                space(it);
                match it.next()? {
                    ',' => {}
                    ']' => return Some(Json::List(l)),
                    _ => return None,
                }
            }
        }
        '{' => {
            let mut m = vec![];
            space(it);
            if it.next_if_eq(&'}').is_some() {
                return Some(Json::Map(m));
            }
            loop {
                space(it);
                let key = if it.next()? == '"' { string(it)? } else { return None };
                space(it);
                if it.next()? != ':' {
                    return None;
                }
                m.push((key, value(it, depth + 1)?));
                space(it);
                match it.next()? {
                    ',' => {}
                    '}' => return Some(Json::Map(m)),
                    _ => return None,
                }
            }
        }
        c => {
            let mut word = String::from(c);
            while let Some(c) = it.next_if(|c| c.is_ascii_alphanumeric() || "+-.".contains(*c)) {
                word.push(c);
            }
            match word.as_str() {
                "null" => Some(Json::Null),
                "true" => Some(Json::Bool(true)),
                "false" => Some(Json::Bool(false)),
                n => n.parse().ok().map(Json::Num),
            }
        }
    }
}

/// The rest of a string whose opening quote has been read.
fn string(it: &mut Chars) -> Option<String> {
    let mut units: Vec<u16> = vec![];
    loop {
        let c = match it.next()? {
            '"' => return Some(String::from_utf16_lossy(&units)),
            '\\' => match it.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => {
                    let hex: String = it.by_ref().take(4).collect();
                    units.push(u16::from_str_radix(&hex, 16).ok()?);
                    continue;
                }
                c => c,
            },
            c => c,
        };
        units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
}

pub fn quote(s: &str) -> String {
    let mut o = String::from('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => o.extend(['\\', c]),
            c if c < ' ' => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_messages() {
        let j = Json::parse(r#" {"_event":"x","n":-1.5e1,"l":[{"a":true},[],{}],"s":"R\n\u00e9\" \ud83d\ude00","z":null} "#).unwrap();
        assert_eq!((j.text("_event").as_deref(), j.get("n").and_then(Json::num), j.text("s").as_deref()), (Some("x"), Some(-15.0), Some("R\né\" 😀")));
        let l = j.get("l").unwrap().list();
        assert!(l.len() == 3 && l[0].is("a") && !l[1].is("a") && j.get("z") == Some(&Json::Null));
    }

    #[test]
    fn refuses_the_rest() {
        for bad in ["", "{", "[1,", r#"{"a" 1}"#, "[1]]", "nope", &"[".repeat(99)] {
            assert_eq!(Json::parse(bad), None, "{bad}");
        }
        let odd = "a\"b\\\u{1}é";
        assert_eq!(Json::parse(&quote(odd)), Some(Json::Str(odd.into())));
    }
}
