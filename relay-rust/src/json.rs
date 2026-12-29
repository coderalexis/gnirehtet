/*
 * Copyright (C) 2017 Genymobile
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! JSON, as far as it is necessary: write any value, but only read flat objects.

use std::fmt::Write;
use std::iter::Peekable;
use std::str::Chars;

/// The subset of JSON which is necessary here (a dependency would be oversized).
pub enum Json {
    Null,
    Bool(bool),
    Number(u64),
    /// Printed with 3 decimals. It must be finite.
    Decimal(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(&'static str, Json)>),
}

impl Json {
    pub fn string(value: &str) -> Self {
        Json::String(value.to_string())
    }

    pub fn number<T: Into<u64>>(value: T) -> Self {
        Json::Number(value.into())
    }

    pub fn optional<T, F: FnOnce(&T) -> Json>(value: &Option<T>, convert: F) -> Self {
        value.as_ref().map_or(Json::Null, convert)
    }

    pub fn array<T, F: Fn(&T) -> Json>(values: &[T], convert: F) -> Self {
        Json::Array(values.iter().map(convert).collect())
    }

    pub fn to_text(&self) -> String {
        let mut output = String::new();
        self.write(&mut output, 0);
        output
    }

    fn write(&self, output: &mut String, depth: usize) {
        match self {
            Json::Null => output.push_str("null"),
            Json::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
            Json::Number(value) => {
                let _ = write!(output, "{}", value);
            }
            Json::Decimal(value) => {
                let _ = write!(output, "{:.3}", value);
            }
            Json::String(value) => write_string(output, value),
            Json::Array(values) => {
                write_items(output, depth, ('[', ']'), values, |output, value| {
                    value.write(output, depth + 1);
                })
            }
            Json::Object(fields) => write_items(
                output,
                depth,
                ('{', '}'),
                fields,
                |output, (name, value)| {
                    write_string(output, name);
                    output.push_str(": ");
                    value.write(output, depth + 1);
                },
            ),
        }
    }
}

fn write_items<T, F: Fn(&mut String, &T)>(
    output: &mut String,
    depth: usize,
    (open, close): (char, char),
    items: &[T],
    write_item: F,
) {
    const INDENT: &str = "  ";
    output.push(open);
    for (i, item) in items.iter().enumerate() {
        output.push_str(if i == 0 { "\n" } else { ",\n" });
        output.push_str(&INDENT.repeat(depth + 1));
        write_item(output, item);
    }
    if !items.is_empty() {
        output.push('\n');
        output.push_str(&INDENT.repeat(depth));
    }
    output.push(close);
}

/// The output only contains ASCII characters, so that it does not depend on the encoding of the
/// terminal.
fn write_string(output: &mut String, value: &str) {
    output.push('"');
    for c in value.chars() {
        match c {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            ' '..='~' => output.push(c),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(output, "\\u{:04x}", unit);
                }
            }
        }
    }
    output.push('"');
}

/// A value of a flat object.
#[derive(Debug, PartialEq, Eq)]
pub enum FlatValue {
    Bool(bool),
    Integer(i64),
    String(String),
}

/// An object which does not contain any object, array, decimal number nor `null`.
#[derive(Debug, PartialEq, Eq)]
pub struct FlatObject(Vec<(String, FlatValue)>);

impl FlatObject {
    /// Return `None` if the text is anything else than a single flat object.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parser = Parser(text.chars().peekable());
        let object = parser.object()?;
        parser.skip_spaces();
        parser.0.next().is_none().then_some(object)
    }

    fn get(&self, key: &str) -> Option<&FlatValue> {
        self.0
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    pub fn string(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            FlatValue::String(value) => Some(value),
            _ => None,
        }
    }

    /// Return a number which is not negative.
    pub fn number(&self, key: &str) -> Option<u64> {
        match self.get(key)? {
            FlatValue::Integer(value) => u64::try_from(*value).ok(),
            _ => None,
        }
    }
}

struct Parser<'a>(Peekable<Chars<'a>>);

impl Parser<'_> {
    fn skip_spaces(&mut self) {
        while self
            .0
            .next_if(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
            .is_some()
        {}
    }

    /// Consume a character, possibly after some spaces.
    fn expect(&mut self, expected: char) -> Option<()> {
        self.skip_spaces();
        self.0.next_if_eq(&expected).map(|_| ())
    }

    fn object(&mut self) -> Option<FlatObject> {
        let mut fields = Vec::new();
        self.expect('{')?;
        if self.expect('}').is_some() {
            return Some(FlatObject(fields));
        }
        loop {
            let key = self.string()?;
            self.expect(':')?;
            fields.push((key, self.value()?));
            if self.expect(',').is_none() {
                self.expect('}')?;
                return Some(FlatObject(fields));
            }
        }
    }

    fn value(&mut self) -> Option<FlatValue> {
        self.skip_spaces();
        if self.0.peek() == Some(&'"') {
            return self.string().map(FlatValue::String);
        }
        let mut token = String::new();
        while let Some(c) = self
            .0
            .next_if(|c| c.is_ascii_alphanumeric() || "+-.".contains(*c))
        {
            token.push(c);
        }
        match token.as_str() {
            "true" => Some(FlatValue::Bool(true)),
            "false" => Some(FlatValue::Bool(false)),
            // accepted by Rust, but not by JSON
            _ if token.starts_with('+') => None,
            _ => token.parse().ok().map(FlatValue::Integer),
        }
    }

    fn string(&mut self) -> Option<String> {
        self.expect('"')?;
        let mut string = String::new();
        loop {
            match self.0.next()? {
                '"' => return Some(string),
                '\\' => string.push(self.escaped()?),
                c if c.is_ascii_control() => return None,
                c => string.push(c),
            }
        }
    }

    fn escaped(&mut self) -> Option<char> {
        Some(match self.0.next()? {
            c @ ('"' | '\\' | '/') => c,
            'b' => '\u{8}',
            'f' => '\u{c}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' => {
                let mut units = vec![self.code_unit()?];
                if matches!(units[0], 0xd800..=0xdbff) {
                    // it must be followed by the second half of the character
                    self.0.next_if_eq(&'\\')?;
                    self.0.next_if_eq(&'u')?;
                    units.push(self.code_unit()?);
                }
                char::decode_utf16(units).next()?.ok()?
            }
            _ => return None,
        })
    }

    /// Parse 4 hexadecimal digits.
    fn code_unit(&mut self) -> Option<u16> {
        let mut unit = 0;
        for _ in 0..4 {
            unit = unit << 4 | self.0.next()?.to_digit(16)? as u16;
        }
        Some(unit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_decimals() {
        let json = Json::Object(vec![
            ("a", Json::Decimal(0.0)),
            ("b", Json::Decimal(12.34567)),
            ("c", Json::Number(u64::MAX)),
        ]);
        let expected = "{\n  \"a\": 0.000,\n  \"b\": 12.346,\n  \"c\": 18446744073709551615\n}";
        assert_eq!(expected, json.to_text());
    }

    #[test]
    fn parse_values() {
        let text = r#" { "a" : "b", "n":-12,"big":5000000000 ,"yes":true, "no": false,"" : ""} "#;
        let object = FlatObject::parse(text).unwrap();
        assert_eq!(6, object.0.len());
        assert_eq!(Some("b"), object.string("a"));
        assert_eq!(Some(&FlatValue::Integer(-12)), object.get("n"));
        assert_eq!(None, object.number("n"));
        assert_eq!(Some(5_000_000_000), object.number("big"));
        assert_eq!(Some(&FlatValue::Bool(true)), object.get("yes"));
        assert_eq!(Some(&FlatValue::Bool(false)), object.get("no"));
        assert_eq!(Some(""), object.string(""));
        // missing, or another type
        assert_eq!(None, object.string("other"));
        assert_eq!(None, object.string("big"));
        assert_eq!(None, object.number("a"));
        assert_eq!(Some(FlatObject(vec![])), FlatObject::parse("{}"));
    }

    #[test]
    fn parse_strings() {
        let parse = |string: &str| {
            let object = FlatObject::parse(&format!("{{\"a\":\"{}\"}}", string))?;
            object.string("a").map(String::from)
        };
        assert_eq!("{\"é\\/", parse(r#"{\"é\\\/"#).unwrap());
        assert_eq!("\u{8}\u{c}\n\r\t", parse(r"\b\f\n\r\t").unwrap());
        assert_eq!("é€😀!", parse(r"\u00e9\u20AC\ud83d\ude00!").unwrap());
        for invalid in [
            r"\x",
            r"\u12",
            r"\u12g4",
            r"\ud83d",
            r"\ud83d\u0041",
            r"\ude00",
            "\n",
            "\\",
        ] {
            assert_eq!(None, parse(invalid), "{:?}", invalid);
        }
    }

    #[test]
    fn parse_invalid_objects() {
        let valid = r#"{"a":"b","c":1}"#;
        assert!(FlatObject::parse(valid).is_some());
        for end in 0..valid.len() {
            assert_eq!(None, FlatObject::parse(&valid[..end]));
        }
        for invalid in [
            r#"{"a":1}{"#,
            r#"{"a":1,}"#,
            r#"{"a" 1}"#,
            r#"{a:1}"#,
            r#"{"a":}"#,
            r#"{"a":-}"#,
            r#"{"a":+1}"#,
            r#"{"a":1.5}"#,
            r#"{"a":99999999999999999999}"#,
            r#"{"a":null}"#,
            r#"{"a":{"b":1}}"#,
            r#"{"a":[1]}"#,
            r#"[1]"#,
        ] {
            assert_eq!(None, FlatObject::parse(invalid), "{}", invalid);
        }
    }
}
