use super::FlowDslError;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TokenKind {
    Ident(String),
    String(String),
    Int(i64),
    Float(f64),
    Time(i32),
    DurationMs(i64),
    Percent(i32),
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    LParen,
    RParen,
    Comma,
    Colon,
    Slash,
    DotDot,
    Op(String),
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Token {
    pub(crate) kind: TokenKind,
    pub(crate) line: usize,
    pub(crate) column: usize,
}

pub(crate) fn tokenize(input: &str) -> Result<Vec<Token>, FlowDslError> {
    let bytes = input.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut line = 1usize;
    let mut col = 1usize;

    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch == ' ' || ch == '\t' || ch == '\r' {
            i += 1;
            col += 1;
            continue;
        }
        if ch == '\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if ch == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if ch == '#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start_line = line;
        let start_col = col;
        match ch {
            '{' => {
                tokens.push(Token {
                    kind: TokenKind::LBrace,
                    line: start_line,
                    column: start_col,
                });
                i += 1;
                col += 1;
            }
            '}' => {
                tokens.push(Token {
                    kind: TokenKind::RBrace,
                    line: start_line,
                    column: start_col,
                });
                i += 1;
                col += 1;
            }
            '[' => {
                tokens.push(Token {
                    kind: TokenKind::LBracket,
                    line: start_line,
                    column: start_col,
                });
                i += 1;
                col += 1;
            }
            ']' => {
                tokens.push(Token {
                    kind: TokenKind::RBracket,
                    line: start_line,
                    column: start_col,
                });
                i += 1;
                col += 1;
            }
            '(' => {
                tokens.push(Token {
                    kind: TokenKind::LParen,
                    line: start_line,
                    column: start_col,
                });
                i += 1;
                col += 1;
            }
            ')' => {
                tokens.push(Token {
                    kind: TokenKind::RParen,
                    line: start_line,
                    column: start_col,
                });
                i += 1;
                col += 1;
            }
            ',' => {
                tokens.push(Token {
                    kind: TokenKind::Comma,
                    line: start_line,
                    column: start_col,
                });
                i += 1;
                col += 1;
            }
            ':' => {
                tokens.push(Token {
                    kind: TokenKind::Colon,
                    line: start_line,
                    column: start_col,
                });
                i += 1;
                col += 1;
            }
            '/' => {
                tokens.push(Token {
                    kind: TokenKind::Slash,
                    line: start_line,
                    column: start_col,
                });
                i += 1;
                col += 1;
            }
            '.' if i + 1 < bytes.len() && bytes[i + 1] == b'.' => {
                tokens.push(Token {
                    kind: TokenKind::DotDot,
                    line: start_line,
                    column: start_col,
                });
                i += 2;
                col += 2;
            }
            '!' | '=' | '<' | '>' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'=' {
                    let op = format!("{ch}=");
                    tokens.push(Token {
                        kind: TokenKind::Op(op),
                        line: start_line,
                        column: start_col,
                    });
                    i += 2;
                    col += 2;
                } else {
                    tokens.push(Token {
                        kind: TokenKind::Op(ch.to_string()),
                        line: start_line,
                        column: start_col,
                    });
                    i += 1;
                    col += 1;
                }
            }
            '&' if i + 1 < bytes.len() && bytes[i + 1] == b'&' => {
                tokens.push(Token {
                    kind: TokenKind::Ident("and".to_owned()),
                    line: start_line,
                    column: start_col,
                });
                i += 2;
                col += 2;
            }
            '|' if i + 1 < bytes.len() && bytes[i + 1] == b'|' => {
                tokens.push(Token {
                    kind: TokenKind::Ident("or".to_owned()),
                    line: start_line,
                    column: start_col,
                });
                i += 2;
                col += 2;
            }
            '"' => {
                let (text, next_i, next_line, next_col) =
                    lex_string(input, i, start_line, start_col)?;
                tokens.push(Token {
                    kind: TokenKind::String(text),
                    line: start_line,
                    column: start_col,
                });
                i = next_i;
                line = next_line;
                col = next_col;
            }
            c if c.is_ascii_digit()
                || (c == '-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()) =>
            {
                let (kind, consumed) = lex_number_or_time(input, i, start_line, start_col)?;
                tokens.push(Token {
                    kind,
                    line: start_line,
                    column: start_col,
                });
                i += consumed;
                col += consumed;
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < bytes.len() {
                    let b = bytes[i] as char;
                    if b.is_ascii_alphanumeric() || b == '_' || b == '-' {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let word = input[start..i].to_owned();
                col += i - start;
                tokens.push(Token {
                    kind: TokenKind::Ident(word),
                    line: start_line,
                    column: start_col,
                });
            }
            _ => {
                return Err(FlowDslError::new(
                    start_line,
                    start_col,
                    format!("unexpected character '{ch}'"),
                ));
            }
        }
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        line,
        column: col,
    });
    Ok(tokens)
}

fn lex_string(
    input: &str,
    start: usize,
    mut line: usize,
    mut col: usize,
) -> Result<(String, usize, usize, usize), FlowDslError> {
    let mut out = String::new();
    let mut chars = input[start + 1..].char_indices();
    col += 1;
    while let Some((rel, ch)) = chars.next() {
        if ch == '"' {
            let next_i = start + 1 + rel + 1;
            return Ok((out, next_i, line, col + 1));
        }
        if ch == '\n' {
            return Err(FlowDslError::new(line, col, "unterminated string literal"));
        }
        if ch == '\\' {
            col += 1;
            let Some((_, esc)) = chars.next() else {
                return Err(FlowDslError::new(line, col, "unterminated escape sequence"));
            };
            match esc {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                other => out.push(other),
            }
            col += 1;
        } else {
            out.push(ch);
            if ch == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
    }
    Err(FlowDslError::new(line, col, "unterminated string literal"))
}

fn lex_number_or_time(
    input: &str,
    start: usize,
    line: usize,
    col: usize,
) -> Result<(TokenKind, usize), FlowDslError> {
    let bytes = input.as_bytes();
    let mut i = start;
    if bytes[i] == b'-' {
        i += 1;
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    // Check HH:MM time literal (only for non-negative integers).
    if start == digits_start
        && i < bytes.len()
        && bytes[i] == b':'
        && i + 2 < bytes.len()
        && bytes[i + 1].is_ascii_digit()
        && bytes[i + 2].is_ascii_digit()
    {
        let hour: i32 = input[start..i]
            .parse()
            .map_err(|_| FlowDslError::new(line, col, "invalid hour in time literal"))?;
        let min_end = i + 3;
        let minute: i32 = input[i + 1..min_end]
            .parse()
            .map_err(|_| FlowDslError::new(line, col, "invalid minute in time literal"))?;
        let total = hour * 60 + minute;
        if !(0..=24 * 60).contains(&total) || minute >= 60 || (hour == 24 && minute != 0) {
            return Err(FlowDslError::new(
                line,
                col,
                format!("time out of range: {}", &input[start..min_end]),
            ));
        }
        return Ok((TokenKind::Time(total), min_end - start));
    }
    // Check floating point (but NOT `..` range operator).
    if i < bytes.len() && bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let val: f64 = input[start..i]
            .parse()
            .map_err(|_| FlowDslError::new(line, col, "invalid number"))?;
        return Ok((TokenKind::Float(val), i - start));
    }

    let num: i64 = input[start..i]
        .parse()
        .map_err(|_| FlowDslError::new(line, col, "invalid integer"))?;

    // Check suffixes: `%`, `ms`, `s`, `m`, `h`, `d`
    if i < bytes.len() && bytes[i] == b'%' {
        let pct = i32::try_from(num)
            .map_err(|_| FlowDslError::new(line, col, "percentage out of range"))?;
        return Ok((TokenKind::Percent(pct), i + 1 - start));
    }
    if i + 1 < bytes.len() && &bytes[i..i + 2] == b"ms" && !is_ident_cont(bytes.get(i + 2)) {
        return Ok((TokenKind::DurationMs(num), i + 2 - start));
    }
    if i < bytes.len() && !is_ident_cont(bytes.get(i + 1)) {
        match bytes[i] {
            b's' => {
                return Ok((
                    TokenKind::DurationMs(num.saturating_mul(1_000)),
                    i + 1 - start,
                ));
            }
            b'm' => {
                return Ok((
                    TokenKind::DurationMs(num.saturating_mul(60_000)),
                    i + 1 - start,
                ));
            }
            b'h' => {
                return Ok((
                    TokenKind::DurationMs(num.saturating_mul(3_600_000)),
                    i + 1 - start,
                ));
            }
            b'd' => {
                return Ok((
                    TokenKind::DurationMs(num.saturating_mul(86_400_000)),
                    i + 1 - start,
                ));
            }
            _ => {}
        }
    }

    Ok((TokenKind::Int(num), i - start))
}

fn is_ident_cont(byte: Option<&u8>) -> bool {
    matches!(byte, Some(b) if b.is_ascii_alphanumeric() || *b == b'_')
}
