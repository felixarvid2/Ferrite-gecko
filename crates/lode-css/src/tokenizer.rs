//! CSS Syntax Module Level 3 §4 tokenizer.

/// A CSS token. Numeric values are `f64` (clamped to finite values).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Token {
    Ident(String),
    Function(String),
    AtKeyword(String),
    /// `#name`; `is_id` is true when the name is a valid identifier.
    Hash {
        value: String,
        is_id: bool,
    },
    String(String),
    BadString,
    Url(String),
    BadUrl,
    Delim(char),
    Number {
        value: f64,
        is_int: bool,
    },
    Percentage(f64),
    Dimension {
        value: f64,
        is_int: bool,
        unit: String,
    },
    Whitespace,
    Cdo,
    Cdc,
    Colon,
    Semicolon,
    Comma,
    LBracket,
    RBracket,
    LParen,
    RParen,
    LBrace,
    RBrace,
}

fn preprocess(input: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(input.len());
    let mut it = input.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                out.push('\n');
            }
            '\x0C' => out.push('\n'),
            '\0' => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

fn is_ws(c: char) -> bool {
    matches!(c, '\n' | '\t' | ' ')
}
fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}
fn is_name_char(c: char) -> bool {
    is_ident_start(c) || c.is_ascii_digit() || c == '-'
}
fn is_non_printable(c: char) -> bool {
    matches!(c, '\0'..='\x08' | '\x0B' | '\x0E'..='\x1F' | '\x7F')
}

struct Tokenizer {
    c: Vec<char>,
    i: usize,
    /// Inside the value of a `unicode-range` declaration: `U+0025-00FF` is one token there (an
    /// [`Token::Ident`] holding the whole text), and an ordinary sequence of tokens elsewhere
    /// (`u+b` is a selector).
    unicode_range: bool,
}

impl Tokenizer {
    fn at(&self, off: usize) -> Option<char> {
        self.c.get(self.i + off).copied()
    }

    fn valid_escape(a: Option<char>, b: Option<char>) -> bool {
        a == Some('\\') && b != Some('\n')
    }

    fn would_start_ident(&self, off: usize) -> bool {
        match self.at(off) {
            Some('-') => match self.at(off + 1) {
                Some(c) if is_ident_start(c) || c == '-' => true,
                c => Self::valid_escape(c, self.at(off + 2)),
            },
            Some('\\') => Self::valid_escape(self.at(off), self.at(off + 1)),
            Some(c) => is_ident_start(c),
            None => false,
        }
    }

    fn would_start_number(&self, off: usize) -> bool {
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        match self.at(off) {
            Some('+' | '-') => {
                digit(self.at(off + 1))
                    || (self.at(off + 1) == Some('.') && digit(self.at(off + 2)))
            }
            Some('.') => digit(self.at(off + 1)),
            c => digit(c),
        }
    }

    fn consume_comments(&mut self) {
        while self.at(0) == Some('/') && self.at(1) == Some('*') {
            self.i += 2;
            loop {
                match self.at(0) {
                    None => return,
                    Some('*') if self.at(1) == Some('/') => {
                        self.i += 2;
                        break;
                    }
                    _ => self.i += 1,
                }
            }
        }
    }

    /// Called with the backslash already consumed.
    fn consume_escape(&mut self) -> char {
        match self.at(0) {
            None => '\u{FFFD}',
            Some(c) if c.is_ascii_hexdigit() => {
                let mut v: u32 = 0;
                let mut n = 0;
                while n < 6 {
                    match self.at(0).and_then(|c| c.to_digit(16)) {
                        Some(d) => {
                            v = v * 16 + d;
                            self.i += 1;
                            n += 1;
                        }
                        None => break,
                    }
                }
                if self.at(0).is_some_and(is_ws) {
                    self.i += 1;
                }
                if v == 0 {
                    '\u{FFFD}'
                } else {
                    char::from_u32(v).unwrap_or('\u{FFFD}')
                }
            }
            Some(c) => {
                self.i += 1;
                c
            }
        }
    }

    fn consume_name(&mut self) -> String {
        let mut s = String::new();
        loop {
            match self.at(0) {
                Some(c) if is_name_char(c) => {
                    s.push(c);
                    self.i += 1;
                }
                Some('\\') if Self::valid_escape(self.at(0), self.at(1)) => {
                    self.i += 1;
                    s.push(self.consume_escape());
                }
                _ => return s,
            }
        }
    }

    fn consume_number(&mut self) -> (f64, bool) {
        let mut repr = String::new();
        let mut is_int = true;
        if let Some(c @ ('+' | '-')) = self.at(0) {
            repr.push(c);
            self.i += 1;
        }
        while let Some(c) = self.at(0).filter(char::is_ascii_digit) {
            repr.push(c);
            self.i += 1;
        }
        if self.at(0) == Some('.') && self.at(1).is_some_and(|c| c.is_ascii_digit()) {
            repr.push('.');
            self.i += 1;
            is_int = false;
            while let Some(c) = self.at(0).filter(char::is_ascii_digit) {
                repr.push(c);
                self.i += 1;
            }
        }
        if matches!(self.at(0), Some('e' | 'E')) {
            let sign = matches!(self.at(1), Some('+' | '-'));
            let d = if sign { self.at(2) } else { self.at(1) };
            if d.is_some_and(|c| c.is_ascii_digit()) {
                repr.push('e');
                self.i += 1;
                if sign {
                    repr.push(self.at(0).unwrap_or('+'));
                    self.i += 1;
                }
                is_int = false;
                while let Some(c) = self.at(0).filter(char::is_ascii_digit) {
                    repr.push(c);
                    self.i += 1;
                }
            }
        }
        let v = repr.parse::<f64>().unwrap_or(0.0);
        let v = if v.is_finite() {
            v
        } else {
            v.signum() * f64::from(f32::MAX)
        };
        (v, is_int)
    }

    fn consume_numeric(&mut self) -> Token {
        let (value, is_int) = self.consume_number();
        if self.would_start_ident(0) {
            let unit = self.consume_name();
            Token::Dimension {
                value,
                is_int,
                unit,
            }
        } else if self.at(0) == Some('%') {
            self.i += 1;
            Token::Percentage(value)
        } else {
            Token::Number { value, is_int }
        }
    }

    fn consume_string(&mut self, ending: char) -> Token {
        let mut s = String::new();
        loop {
            match self.at(0) {
                None => return Token::String(s),
                Some(c) if c == ending => {
                    self.i += 1;
                    return Token::String(s);
                }
                Some('\n') => return Token::BadString,
                Some('\\') => {
                    self.i += 1;
                    match self.at(0) {
                        None => {}
                        Some('\n') => self.i += 1,
                        Some(_) => s.push(self.consume_escape()),
                    }
                }
                Some(c) => {
                    s.push(c);
                    self.i += 1;
                }
            }
        }
    }

    fn consume_bad_url_remnants(&mut self) {
        loop {
            match self.at(0) {
                None => return,
                Some(')') => {
                    self.i += 1;
                    return;
                }
                Some('\\') if Self::valid_escape(self.at(0), self.at(1)) => {
                    self.i += 1;
                    self.consume_escape();
                }
                _ => self.i += 1,
            }
        }
    }

    fn consume_url(&mut self) -> Token {
        while self.at(0).is_some_and(is_ws) {
            self.i += 1;
        }
        let mut s = String::new();
        loop {
            match self.at(0) {
                None => return Token::Url(s),
                Some(')') => {
                    self.i += 1;
                    return Token::Url(s);
                }
                Some(c) if is_ws(c) => {
                    while self.at(0).is_some_and(is_ws) {
                        self.i += 1;
                    }
                    match self.at(0) {
                        None => return Token::Url(s),
                        Some(')') => {
                            self.i += 1;
                            return Token::Url(s);
                        }
                        _ => {
                            self.consume_bad_url_remnants();
                            return Token::BadUrl;
                        }
                    }
                }
                Some('"' | '\'' | '(') => {
                    self.consume_bad_url_remnants();
                    return Token::BadUrl;
                }
                Some(c) if is_non_printable(c) => {
                    self.consume_bad_url_remnants();
                    return Token::BadUrl;
                }
                Some('\\') => {
                    if Self::valid_escape(self.at(0), self.at(1)) {
                        self.i += 1;
                        s.push(self.consume_escape());
                    } else {
                        self.consume_bad_url_remnants();
                        return Token::BadUrl;
                    }
                }
                Some(c) => {
                    s.push(c);
                    self.i += 1;
                }
            }
        }
    }

    fn consume_ident_like(&mut self) -> Token {
        let name = self.consume_name();
        if self.at(0) == Some('(') {
            self.i += 1;
            if name.eq_ignore_ascii_case("url") {
                let mut k = 0;
                while self.at(k).is_some_and(is_ws) {
                    k += 1;
                }
                if matches!(self.at(k), Some('"' | '\'')) {
                    return Token::Function(name);
                }
                return self.consume_url();
            }
            return Token::Function(name);
        }
        Token::Ident(name)
    }

    /// A `<urange>` (CSS Syntax 3 §7): `U+` and up to six hex digits or `?`, or two hex numbers
    /// of up to six digits around `-`. Returns it as an identifier holding the source text.
    fn consume_unicode_range(&mut self) -> Token {
        let mut text = String::new();
        text.extend(self.c[self.i..self.i + 2].iter());
        self.i += 2;
        let mut digits = 0;
        let mut question = false;
        while digits < 6 {
            match self.at(0) {
                Some(c) if c.is_ascii_hexdigit() && !question => {}
                Some('?') => question = true,
                _ => break,
            }
            text.extend(self.at(0));
            self.i += 1;
            digits += 1;
        }
        if !question && self.at(0) == Some('-') && self.at(1).is_some_and(|c| c.is_ascii_hexdigit())
        {
            text.push('-');
            self.i += 1;
            let mut digits = 0;
            while digits < 6 && self.at(0).is_some_and(|c| c.is_ascii_hexdigit()) {
                text.extend(self.at(0));
                self.i += 1;
                digits += 1;
            }
        }
        Token::Ident(text)
    }

    fn next_token(&mut self) -> Option<Token> {
        self.consume_comments();
        let c = self.at(0)?;
        if self.unicode_range
            && matches!(c, 'u' | 'U')
            && self.at(1) == Some('+')
            && self
                .at(2)
                .is_some_and(|h| h.is_ascii_hexdigit() || h == '?')
        {
            return Some(self.consume_unicode_range());
        }
        let simple = |s: &mut Self, t: Token| {
            s.i += 1;
            Some(t)
        };
        match c {
            c if is_ws(c) => {
                while self.at(0).is_some_and(is_ws) {
                    self.i += 1;
                }
                Some(Token::Whitespace)
            }
            '"' | '\'' => {
                self.i += 1;
                Some(self.consume_string(c))
            }
            '#' => {
                let name_next = self.at(1).is_some_and(is_name_char)
                    || Self::valid_escape(self.at(1), self.at(2));
                if name_next {
                    let is_id = self.would_start_ident(1);
                    self.i += 1;
                    Some(Token::Hash {
                        value: self.consume_name(),
                        is_id,
                    })
                } else {
                    simple(self, Token::Delim('#'))
                }
            }
            '(' => simple(self, Token::LParen),
            ')' => simple(self, Token::RParen),
            ',' => simple(self, Token::Comma),
            ':' => simple(self, Token::Colon),
            ';' => simple(self, Token::Semicolon),
            '[' => simple(self, Token::LBracket),
            ']' => simple(self, Token::RBracket),
            '{' => simple(self, Token::LBrace),
            '}' => simple(self, Token::RBrace),
            '+' | '.' => {
                if self.would_start_number(0) {
                    Some(self.consume_numeric())
                } else {
                    simple(self, Token::Delim(c))
                }
            }
            '-' => {
                if self.would_start_number(0) {
                    Some(self.consume_numeric())
                } else if self.at(1) == Some('-') && self.at(2) == Some('>') {
                    self.i += 3;
                    Some(Token::Cdc)
                } else if self.would_start_ident(0) {
                    Some(self.consume_ident_like())
                } else {
                    simple(self, Token::Delim('-'))
                }
            }
            '<' => {
                if self.at(1) == Some('!') && self.at(2) == Some('-') && self.at(3) == Some('-') {
                    self.i += 4;
                    Some(Token::Cdo)
                } else {
                    simple(self, Token::Delim('<'))
                }
            }
            '@' => {
                if self.would_start_ident(1) {
                    self.i += 1;
                    Some(Token::AtKeyword(self.consume_name()))
                } else {
                    simple(self, Token::Delim('@'))
                }
            }
            '\\' => {
                if Self::valid_escape(self.at(0), self.at(1)) {
                    Some(self.consume_ident_like())
                } else {
                    simple(self, Token::Delim('\\'))
                }
            }
            c if c.is_ascii_digit() => Some(self.consume_numeric()),
            c if is_ident_start(c) => Some(self.consume_ident_like()),
            c => simple(self, Token::Delim(c)),
        }
    }
}

/// Tokenizes `input` (after CSS preprocessing). Never fails.
pub(crate) fn tokenize(input: &str) -> Vec<Token> {
    let mut t = Tokenizer {
        c: preprocess(input),
        i: 0,
        unicode_range: false,
    };
    let mut out = Vec::new();
    while let Some(tok) = t.next_token() {
        match &tok {
            Token::Ident(n) if n.eq_ignore_ascii_case("unicode-range") => t.unicode_range = true,
            Token::Semicolon | Token::LBrace | Token::RBrace => t.unicode_range = false,
            _ => {}
        }
        out.push(tok);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ident(s: &str) -> Token {
        Token::Ident(s.into())
    }

    #[test]
    fn basic_tokens() {
        assert_eq!(
            tokenize("a{b:c;}"),
            vec![
                ident("a"),
                Token::LBrace,
                ident("b"),
                Token::Colon,
                ident("c"),
                Token::Semicolon,
                Token::RBrace
            ]
        );
    }

    #[test]
    fn numbers_and_dimensions() {
        assert_eq!(
            tokenize("12"),
            vec![Token::Number {
                value: 12.0,
                is_int: true
            }]
        );
        assert_eq!(
            tokenize("+.5"),
            vec![Token::Number {
                value: 0.5,
                is_int: false
            }]
        );
        assert_eq!(
            tokenize("1e2"),
            vec![Token::Number {
                value: 100.0,
                is_int: false
            }]
        );
        assert_eq!(tokenize("50%"), vec![Token::Percentage(50.0)]);
        assert_eq!(
            tokenize("-3.5px"),
            vec![Token::Dimension {
                value: -3.5,
                is_int: false,
                unit: "px".into()
            }]
        );
        // `1e` followed by non-digit: unit is "e".
        assert_eq!(
            tokenize("1em"),
            vec![Token::Dimension {
                value: 1.0,
                is_int: true,
                unit: "em".into()
            }]
        );
        assert_eq!(tokenize("-"), vec![Token::Delim('-')]);
        assert_eq!(tokenize("1e999").len(), 1);
    }

    #[test]
    fn strings_and_bad_strings() {
        assert_eq!(tokenize("\"a\\\"b\""), vec![Token::String("a\"b".into())]);
        assert_eq!(tokenize("'a\\\nb'"), vec![Token::String("ab".into())]);
        assert_eq!(tokenize("\"abc"), vec![Token::String("abc".into())]);
        assert_eq!(
            tokenize("\"a\nb\""),
            vec![
                Token::BadString,
                Token::Whitespace,
                ident("b"),
                Token::String(String::new())
            ]
        );
    }

    #[test]
    fn escapes() {
        assert_eq!(tokenize("\\41 b"), vec![ident("Ab")]);
        assert_eq!(tokenize("\\0 "), vec![ident("\u{FFFD}")]);
        assert_eq!(tokenize("\\110000"), vec![ident("\u{FFFD}")]);
        assert_eq!(tokenize("a\\:b"), vec![ident("a:b")]);
        assert_eq!(
            tokenize("\\\n"),
            vec![Token::Delim('\\'), Token::Whitespace]
        );
    }

    #[test]
    fn urls() {
        assert_eq!(tokenize("url(  a.png )"), vec![Token::Url("a.png".into())]);
        assert_eq!(tokenize("url(a b)"), vec![Token::BadUrl]);
        assert_eq!(
            tokenize("url(a'b) x"),
            vec![Token::BadUrl, Token::Whitespace, ident("x")]
        );
        assert_eq!(
            tokenize("url( \"a\")"),
            vec![
                Token::Function("url".into()),
                Token::Whitespace,
                Token::String("a".into()),
                Token::RParen
            ]
        );
        assert_eq!(tokenize("URL(x)"), vec![Token::Url("x".into())]);
    }

    #[test]
    fn hash_at_cdo_cdc_comments() {
        assert_eq!(
            tokenize("#abc"),
            vec![Token::Hash {
                value: "abc".into(),
                is_id: true
            }]
        );
        assert_eq!(
            tokenize("#1ab"),
            vec![Token::Hash {
                value: "1ab".into(),
                is_id: false
            }]
        );
        assert_eq!(tokenize("#"), vec![Token::Delim('#')]);
        assert_eq!(tokenize("@media"), vec![Token::AtKeyword("media".into())]);
        assert_eq!(tokenize("@ "), vec![Token::Delim('@'), Token::Whitespace]);
        assert_eq!(
            tokenize("<!-- -->"),
            vec![Token::Cdo, Token::Whitespace, Token::Cdc]
        );
        assert_eq!(tokenize("a/*x*/b"), vec![ident("a"), ident("b")]);
        assert_eq!(tokenize("a/*unterminated"), vec![ident("a")]);
        assert_eq!(tokenize("--x"), vec![ident("--x")]);
    }

    #[test]
    fn preprocessing() {
        assert_eq!(
            tokenize("a\r\nb"),
            vec![ident("a"), Token::Whitespace, ident("b")]
        );
        assert_eq!(tokenize("a\0b"), vec![ident("a\u{FFFD}b")]);
        assert_eq!(
            tokenize("a\x0Cb"),
            vec![ident("a"), Token::Whitespace, ident("b")]
        );
    }

    #[test]
    fn functions() {
        assert_eq!(
            tokenize("rgb(1,2)"),
            vec![
                Token::Function("rgb".into()),
                Token::Number {
                    value: 1.0,
                    is_int: true
                },
                Token::Comma,
                Token::Number {
                    value: 2.0,
                    is_int: true
                },
                Token::RParen
            ]
        );
    }
}
