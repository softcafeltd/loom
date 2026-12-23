use std::ops::Range;

use crate::Problem;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Name,
    Int,
    Float,
    Text,
    BlockText,
    Placeholder,
    Spread,
    Mark(char),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    pub kind: Kind,
    pub text: &'a str,
    pub span: Range<usize>,
}

impl Token<'_> {
    pub(crate) fn is(&self, mark: char) -> bool {
        self.kind == Kind::Mark(mark)
    }

    pub(crate) fn is_name(&self, name: &str) -> bool {
        self.kind == Kind::Name && self.text == name
    }
}

pub(crate) fn lex(source: &str) -> (Vec<Token<'_>>, Vec<Problem>) {
    let mut lexer = Lexer {
        source,
        at: 0,
        tokens: Vec::new(),
        problems: Vec::new(),
    };
    while let Some(next) = lexer.peek() {
        lexer.step(next);
    }
    (lexer.tokens, lexer.problems)
}

struct Lexer<'a> {
    source: &'a str,
    at: usize,
    tokens: Vec<Token<'a>>,
    problems: Vec<Problem>,
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a str {
        self.source.get(self.at..).unwrap_or_default()
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn step(&mut self, next: char) {
        match next {
            ' ' | '\t' | '\r' | '\n' | ',' | '\u{feff}' => self.at += next.len_utf8(),
            '#' => self.at += self.rest().find('\n').unwrap_or(self.rest().len()),
            '"' => self.text(),
            '{' if placeholder_len(self.rest()).is_some() => self.word(Kind::Placeholder),
            '.' if self.rest().starts_with("...") => self.push(Kind::Spread, 3),
            '!' | '$' | '&' | '(' | ')' | ':' | '=' | '@' | '[' | ']' | '{' | '|' | '}' => {
                self.push(Kind::Mark(next), 1);
            }
            'a'..='z' | 'A'..='Z' | '_' => self.word(Kind::Name),
            '0'..='9' | '-' => self.word(Kind::Int),
            other => {
                let span = self.at..self.at + other.len_utf8();
                self.at = span.end;
                self.problems.push(Problem::new(
                    span,
                    format!("Unexpected character {other:?}"),
                ));
            }
        }
    }

    fn push(&mut self, kind: Kind, length: usize) {
        let span = self.at..self.at + length;
        self.at = span.end;
        self.tokens.push(Token {
            kind,
            text: self.source.get(span.clone()).unwrap_or_default(),
            span,
        });
    }

    fn word(&mut self, start: Kind) {
        let rest = self.rest();
        let mut length = 0;
        let mut has_placeholder = false;
        while let Some(tail) = rest.get(length..).filter(|tail| !tail.is_empty()) {
            if let Some(found) = placeholder_len(tail) {
                has_placeholder = true;
                length += found;
                continue;
            }
            let taken = tail
                .find(|c: char| !is_word_part(c, start))
                .unwrap_or(tail.len());
            if taken == 0 {
                break;
            }
            length += taken;
        }
        let kind = match start {
            _ if has_placeholder => Kind::Placeholder,
            Kind::Int => number_kind(rest.get(..length).unwrap_or_default()),
            other => other,
        };
        self.push(kind, length);
    }

    fn text(&mut self) {
        let rest = self.rest();
        let (kind, closed) = if rest.starts_with("\"\"\"") {
            (Kind::BlockText, block_text_len(rest))
        } else {
            (Kind::Text, text_len(rest))
        };
        match closed {
            Ok(length) => self.push(kind, length),
            Err(length) => {
                let span = self.at..self.at + length;
                self.problems
                    .push(Problem::new(span, "This text has no closing quote"));
                self.push(kind, length);
            }
        }
    }
}

fn is_word_part(c: char, start: Kind) -> bool {
    match start {
        Kind::Int => c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-'),
        _ => c.is_ascii_alphanumeric() || c == '_',
    }
}

fn number_kind(text: &str) -> Kind {
    if text.contains(['.', 'e', 'E']) {
        Kind::Float
    } else {
        Kind::Int
    }
}

fn placeholder_len(rest: &str) -> Option<usize> {
    let inside = rest.strip_prefix("{{")?;
    let end = inside.find(['{', '}', '\n', '"', ':', '('])?;
    let (name, close) = inside.split_at_checked(end)?;
    (!name.trim().is_empty() && close.starts_with("}}")).then_some(end + 4)
}

fn text_len(rest: &str) -> Result<usize, usize> {
    let mut escaped = false;
    for (index, c) in rest.char_indices().skip(1) {
        match c {
            '\n' | '\r' => return Err(index),
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return Ok(index + 1),
            _ => {}
        }
    }
    Err(rest.len())
}

fn block_text_len(rest: &str) -> Result<usize, usize> {
    let mut from = 3;
    while let Some(found) = rest.get(from..).and_then(|tail| tail.find("\"\"\"")) {
        let quote = from + found;
        if rest
            .get(..quote)
            .is_some_and(|before| before.ends_with('\\'))
        {
            from = quote + 3;
        } else {
            return Ok(quote + 3);
        }
    }
    Err(rest.len())
}

pub(crate) fn text_value(token: &Token<'_>) -> String {
    if token.kind == Kind::BlockText {
        let inside = token.text.strip_prefix("\"\"\"").unwrap_or(token.text);
        let inside = inside.strip_suffix("\"\"\"").unwrap_or(inside);
        return dedented(&inside.replace("\\\"\"\"", "\"\"\""));
    }
    serde_json::from_str(token.text).unwrap_or_else(|_| token.text.trim_matches('"').to_owned())
}

fn dedented(text: &str) -> String {
    let indent = text
        .lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let lines: Vec<&str> = text
        .lines()
        .enumerate()
        .map(|(number, line)| match number {
            0 => line.trim_start(),
            _ => line.get(indent..).unwrap_or_default(),
        })
        .collect();
    lines.join("\n").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(source: &str) -> Vec<Kind> {
        lex(source).0.into_iter().map(|token| token.kind).collect()
    }

    #[test]
    fn placeholders_stand_for_a_whole_word() {
        assert_eq!(kinds("{{id}}"), [Kind::Placeholder]);
        assert_eq!(kinds("user_{{ kind }}_x"), [Kind::Placeholder]);
        assert_eq!(kinds("1{{zeros}}"), [Kind::Placeholder]);
        assert_eq!(
            kinds("{a{b}}"),
            [
                Kind::Mark('{'),
                Kind::Name,
                Kind::Mark('{'),
                Kind::Name,
                Kind::Mark('}'),
                Kind::Mark('}')
            ]
        );
    }

    #[test]
    fn numbers_text_and_comments_are_told_apart() {
        assert_eq!(
            kinds("-1 1.5 2e3 # note\n..."),
            [Kind::Int, Kind::Float, Kind::Float, Kind::Spread]
        );
        let (tokens, problems) = lex(r#""a \" b" """c "d" e""""#);
        assert_eq!(tokens.len(), 2, "{tokens:?}");
        assert!(problems.is_empty());
        assert_eq!(text_value(&tokens[0]), "a \" b");
        assert_eq!(text_value(&tokens[1]), "c \"d\" e");
    }

    #[test]
    fn unclosed_text_and_odd_characters_are_named() {
        let (_, problems) = lex("\"abc\n ~");
        assert_eq!(problems.len(), 2);
        assert_eq!(problems[0].span, 0..4);
        assert_eq!(problems[1].message, "Unexpected character '~'");
    }

    #[test]
    fn block_text_loses_its_common_indent() {
        let (tokens, _) = lex("\"\"\"\n    First\n      second\n    \"\"\"");
        assert_eq!(text_value(&tokens[0]), "First\n  second");
    }
}
