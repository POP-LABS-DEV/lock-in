//! Minimal JSON and standard base64 for `net_tunnels.json`.
//! The file is the Android tunnel store shape. This is not a policy engine.

#[derive(Debug)]
pub(crate) enum Value {
    String(String),
    Number(i64),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
    Null,
    Bool,
}

impl Value {
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }
}

struct Scan<'a> {
    bytes: &'a [u8],
    at: usize,
}

pub(crate) fn parse_json(text: &str) -> Result<Value, String> {
    let mut scan = Scan {
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = scan.value()?;
    scan.skip();
    if scan.at != scan.bytes.len() {
        return Err("trailing json".to_owned());
    }
    Ok(value)
}

impl Scan<'_> {
    fn skip(&mut self) {
        while self.at < self.bytes.len() && self.bytes[self.at].is_ascii_whitespace() {
            self.at += 1;
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        self.skip();
        let Some(byte) = self.bytes.get(self.at).copied() else {
            return Err("truncated json".to_owned());
        };
        match byte {
            b'"' => Ok(Value::String(self.string()?)),
            b'{' => self.object(),
            b'[' => self.array(),
            b't' => self.literal(b"true", Value::Bool),
            b'f' => self.literal(b"false", Value::Bool),
            b'n' => self.literal(b"null", Value::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => Err("bad json".to_owned()),
        }
    }

    fn literal(&mut self, word: &[u8], value: Value) -> Result<Value, String> {
        if self.bytes[self.at..].starts_with(word) {
            self.at += word.len();
            Ok(value)
        } else {
            Err("bad json literal".to_owned())
        }
    }

    fn object(&mut self) -> Result<Value, String> {
        self.at += 1;
        let mut fields = Vec::new();
        loop {
            self.skip();
            if self.eat(b'}') {
                return Ok(Value::Object(fields));
            }
            if !fields.is_empty() {
                if !self.eat(b',') {
                    return Err("expected comma".to_owned());
                }
                self.skip();
            }
            let key = self.string()?;
            self.skip();
            if !self.eat(b':') {
                return Err("expected colon".to_owned());
            }
            fields.push((key, self.value()?));
        }
    }

    fn array(&mut self) -> Result<Value, String> {
        self.at += 1;
        let mut rows = Vec::new();
        loop {
            self.skip();
            if self.eat(b']') {
                return Ok(Value::Array(rows));
            }
            if !rows.is_empty() {
                if !self.eat(b',') {
                    return Err("expected comma".to_owned());
                }
                self.skip();
            }
            rows.push(self.value()?);
        }
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.at;
        let _ = self.eat(b'-');
        if self.at >= self.bytes.len() || !self.bytes[self.at].is_ascii_digit() {
            return Err("bad number".to_owned());
        }
        while self.at < self.bytes.len() && self.bytes[self.at].is_ascii_digit() {
            self.at += 1;
        }
        if self.at < self.bytes.len() && matches!(self.bytes[self.at], b'.' | b'e' | b'E') {
            return Err("only integers".to_owned());
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| "bad number")?;
        let number = text.parse::<i64>().map_err(|_| "bad number")?;
        Ok(Value::Number(number))
    }

    fn string(&mut self) -> Result<String, String> {
        if !self.eat(b'"') {
            return Err("expected string".to_owned());
        }
        let mut raw = Vec::new();
        while self.at < self.bytes.len() {
            let byte = self.bytes[self.at];
            self.at += 1;
            match byte {
                b'"' => {
                    return String::from_utf8(raw).map_err(|_| "string is not utf-8".to_owned());
                }
                b'\\' => {
                    let ch = self.escape()?;
                    raw.extend(ch.encode_utf8(&mut [0; 4]).as_bytes());
                }
                b if b < 0x20 => return Err("raw control in string".to_owned()),
                b => raw.push(b),
            }
        }
        Err("unterminated string".to_owned())
    }

    fn escape(&mut self) -> Result<char, String> {
        let Some(byte) = self.bytes.get(self.at).copied() else {
            return Err("bad escape".to_owned());
        };
        self.at += 1;
        match byte {
            b'"' | b'\\' | b'/' => Ok(byte as char),
            b'b' => Ok('\u{0008}'),
            b'f' => Ok('\u{000c}'),
            b'n' => Ok('\n'),
            b'r' => Ok('\r'),
            b't' => Ok('\t'),
            b'u' => self.unicode(),
            _ => Err("bad escape".to_owned()),
        }
    }

    fn unicode(&mut self) -> Result<char, String> {
        if self.at + 4 > self.bytes.len() {
            return Err("short unicode escape".to_owned());
        }
        let hex =
            std::str::from_utf8(&self.bytes[self.at..self.at + 4]).map_err(|_| "bad unicode")?;
        self.at += 4;
        let code = u32::from_str_radix(hex, 16).map_err(|_| "bad unicode")?;
        char::from_u32(code).ok_or_else(|| "bad unicode".to_owned())
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.bytes.get(self.at) == Some(&byte) {
            self.at += 1;
            true
        } else {
            false
        }
    }
}

pub(crate) fn decode_b64(text: &str) -> Result<Vec<u8>, String> {
    fn val(byte: u8) -> Result<u8, String> {
        match byte {
            b'A'..=b'Z' => Ok(byte - b'A'),
            b'a'..=b'z' => Ok(byte - b'a' + 26),
            b'0'..=b'9' => Ok(byte - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err("bad base64".to_owned()),
        }
    }
    let bytes: Vec<u8> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if !bytes.len().is_multiple_of(4) {
        return Err("bad base64".to_owned());
    }
    let mut out = Vec::new();
    for chunk in bytes.chunks(4) {
        let pads = chunk.iter().rev().take_while(|byte| **byte == b'=').count();
        if pads > 2 {
            return Err("bad base64".to_owned());
        }
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let c = if pads == 2 { 0 } else { val(chunk[2])? };
        let d = if pads >= 1 { 0 } else { val(chunk[3])? };
        out.push((a << 2) | (b >> 4));
        if pads < 2 {
            out.push((b << 4) | (c >> 2));
        }
        if pads < 1 {
            out.push((c << 6) | d);
        }
    }
    Ok(out)
}
