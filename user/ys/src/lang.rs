//! Line-oriented YarixScript syntax. Strings use JSON escapes.
use alloc::{string::String, vec::Vec};

pub enum Atom {
    Literal(String),
    Variable(String),
}
pub struct Call {
    pub name: String,
    pub args: Vec<(String, Atom)>,
}
pub enum Base {
    Value(Atom),
    Function,
}
pub struct Line {
    pub bind: Option<String>,
    pub expect: bool,
    pub base: Base,
    pub calls: Vec<Call>,
    pub equals: Option<Atom>,
}

struct Parser<'a>(&'a str);
type Parse<T> = Result<T, &'static str>;

impl Parser<'_> {
    fn trim(&mut self) {
        self.0 = self.0.trim_start()
    }
    fn eat(&mut self, token: &str) -> bool {
        self.trim();
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }
    fn word(&mut self) -> Parse<String> {
        self.trim();
        let len = self
            .0
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        if len == 0 {
            return Err("expected a name or value");
        }
        let (word, rest) = self.0.split_at(len);
        self.0 = rest;
        Ok(word.into())
    }
    fn atom(&mut self) -> Parse<Atom> {
        self.trim();
        if !self.0.starts_with('"') {
            let word = self.word()?;
            return Ok(if word.as_bytes()[0].is_ascii_digit() {
                Atom::Literal(word)
            } else {
                Atom::Variable(word)
            });
        }
        let mut escaped = false;
        for (i, c) in self.0.char_indices().skip(1) {
            if c == '"' && !escaped {
                let (s, rest) = self.0.split_at(i + 1);
                self.0 = rest;
                return yarixos_json::parse(s.as_bytes())
                    .ok()
                    .and_then(|v| v.as_str().map(String::from))
                    .map(Atom::Literal)
                    .ok_or("invalid quoted string");
            }
            escaped = c == '\\' && !escaped;
        }
        Err("unterminated string")
    }
    fn args(&mut self) -> Parse<Vec<(String, Atom)>> {
        let mut args = Vec::new();
        if self.eat(")") {
            return Ok(args);
        }
        loop {
            let atom = self.atom()?;
            args.push(if self.eat(":") {
                let Atom::Variable(key) = atom else {
                    return Err("expected argument name");
                };
                (key, self.atom()?)
            } else {
                (String::new(), atom)
            });
            if self.eat(")") {
                break;
            }
            if !self.eat(",") {
                return Err("expected comma or closing parenthesis");
            }
        }
        Ok(args)
    }
}

pub fn parse(s: &str) -> Parse<Option<Line>> {
    let mut p = Parser(s.trim());
    if p.0.is_empty() || p.0.starts_with('#') {
        return Ok(None);
    }
    let bind = if p.eat("let ") {
        let n = p.word()?;
        if n.as_bytes()[0].is_ascii_digit() || !p.eat("=") {
            return Err("expected variable assignment");
        }
        Some(n)
    } else {
        None
    };
    let expect = p.eat("expect ");
    let waiting = p.eat("wait ");
    let atom = p.atom()?;
    let mut calls = Vec::new();
    let base = if p.eat("(") {
        let Atom::Variable(name) = atom else {
            return Err("expected function name");
        };
        if waiting && name != "window" {
            return Err("expected wait window(...)");
        }
        calls.push(Call {
            name,
            args: p.args()?,
        });
        Base::Function
    } else {
        if waiting {
            return Err("expected wait window(...)");
        }
        Base::Value(atom)
    };
    while p.eat(".") {
        let name = p.word()?;
        if !p.eat("(") {
            return Err("expected (");
        }
        calls.push(Call {
            name,
            args: p.args()?,
        });
    }
    let equals = if p.eat("==") { Some(p.atom()?) } else { None };
    if !p.0.trim().is_empty() && !p.0.trim().starts_with('#') {
        return Err("unexpected trailing input");
    }
    Ok(Some(Line {
        bind,
        expect,
        base,
        calls,
        equals,
    }))
}
