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

//! Reader of the JSON documents printed by `gnirehtet` (a dependency would be oversized).

use std::iter::Peekable;
use std::str::Chars;

/// The documents of `gnirehtet` have 4 levels.
const MAX_DEPTH: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    /// Return `None` if the text is not a single valid JSON value.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parser = Parser(text.chars().peekable());
        let value = parser.value(0)?;
        parser.skip_spaces();
        parser.0.next().is_none().then_some(value)
    }

    /// Return the value of a key, or `None` if it is missing or if this is not an object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(fields) => fields
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(value) => Some(*value),
            _ => None,
        }
    }

    /// Return the number if it is an integer which fits in 32 bits.
    pub fn as_u32(&self) -> Option<u32> {
        match self {
            Value::Number(value) if value.fract() == 0.0 => (0.0..=f64::from(u32::MAX))
                .contains(value)
                .then_some(*value as u32),
            _ => None,
        }
    }

    /// Return the number if it is a positive integer which is represented exactly.
    pub fn as_u64(&self) -> Option<u64> {
        const MAX: f64 = 9_007_199_254_740_992.0; // 2^53
        match self {
            Value::Number(value) if value.fract() == 0.0 => {
                (0.0..=MAX).contains(value).then_some(*value as u64)
            }
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(values) => Some(values),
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

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.skip_spaces();
        match self.0.peek()? {
            '{' => self.object(depth),
            '[' => self.array(depth),
            '"' => self.string().map(Value::String),
            _ => self.literal(),
        }
    }

    fn object(&mut self, depth: usize) -> Option<Value> {
        let mut fields = Vec::new();
        self.expect('{')?;
        if self.expect('}').is_some() {
            return Some(Value::Object(fields));
        }
        loop {
            self.skip_spaces();
            let key = self.string()?;
            self.expect(':')?;
            fields.push((key, self.value(depth + 1)?));
            if self.expect(',').is_none() {
                self.expect('}')?;
                return Some(Value::Object(fields));
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<Value> {
        let mut values = Vec::new();
        self.expect('[')?;
        if self.expect(']').is_some() {
            return Some(Value::Array(values));
        }
        loop {
            values.push(self.value(depth + 1)?);
            if self.expect(',').is_none() {
                self.expect(']')?;
                return Some(Value::Array(values));
            }
        }
    }

    fn literal(&mut self) -> Option<Value> {
        let mut token = String::new();
        while let Some(c) = self
            .0
            .next_if(|c| c.is_ascii_alphanumeric() || "+-.".contains(*c))
        {
            token.push(c);
        }
        match token.as_str() {
            "null" => Some(Value::Null),
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            // Rust also accepts "+1", "inf" or "nan"
            _ if token.starts_with(|c: char| c == '-' || c.is_ascii_digit()) => token
                .parse()
                .ok()
                .filter(|number: &f64| number.is_finite())
                .map(Value::Number),
            _ => None,
        }
    }

    fn string(&mut self) -> Option<String> {
        self.0.next_if_eq(&'"')?;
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
    fn parse_document() {
        let text = r#" { "a" : [ {"b": null}, -1.5e2, [] , {} ], "c":true, "d": "\u00e9\ud83d\ude00\n" } "#;
        let value = Value::parse(text).unwrap();
        let array = value.get("a").unwrap().as_array().unwrap();
        assert_eq!(Some(&Value::Null), array[0].get("b"));
        assert_eq!(Value::Number(-150.0), array[1]);
        assert_eq!(Value::Array(vec![]), array[2]);
        assert_eq!(Value::Object(vec![]), array[3]);
        assert_eq!(Some(true), value.get("c").unwrap().as_bool());
        assert_eq!(Some("é😀\n"), value.get("d").unwrap().as_str());
        assert_eq!(None, value.get("e"));
        assert_eq!(None, value.get("c").unwrap().get("c"));
    }

    #[test]
    fn convert_numbers() {
        let number = |text| Value::parse(text).unwrap().as_u32();
        assert_eq!(Some(31416), number("31416"));
        assert_eq!(None, number("-1"));
        assert_eq!(None, number("1.5"));
        assert_eq!(None, number("4294967296"));
        assert_eq!(None, number("\"1\""));
    }

    #[test]
    fn reject_invalid_documents() {
        let valid = r#"{"a":[1,"b\"",{"c":null}]}"#;
        assert!(Value::parse(valid).is_some());
        for end in 0..valid.len() {
            assert_eq!(None, Value::parse(&valid[..end]), "{}", &valid[..end]);
        }
        for invalid in [
            "{}{}",
            "[1,]",
            "{\"a\":1,}",
            "{\"a\" 1}",
            "{a:1}",
            "+1",
            "inf",
            "nan",
            "-inf",
            "1e999",
            "\"\\x\"",
            "\"\\ud83d\"",
            "\"\\ude00\"",
            "\"\n\"",
        ] {
            assert_eq!(None, Value::parse(invalid), "{}", invalid);
        }
    }

    #[test]
    fn limit_depth() {
        let nested = |depth| "[".repeat(depth) + &"]".repeat(depth);
        assert!(Value::parse(&nested(MAX_DEPTH)).is_some());
        assert_eq!(None, Value::parse(&nested(100_000)));
    }
}
