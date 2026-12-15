//! Valve's KeyValues text: `"key" "value"` and `"key" { ... }`. Keys are kept in lower case.

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    Block(Vec<(String, Value)>),
}

/// How deep blocks may lie in one another; past it a file is hostile, not written by hand.
const DEEPEST: usize = 32;

#[derive(PartialEq)]
enum Token {
    Text(String),
    Open,
    Close,
}

struct Tokens<'a> {
    rest: &'a [u8],
}

impl Iterator for Tokens<'_> {
    type Item = Token;
    fn next(&mut self) -> Option<Token> {
        loop {
            let skip = self.rest.iter().position(|b| !b.is_ascii_whitespace() && *b != 0)?;
            self.rest = &self.rest[skip..];
            match self.rest[0] {
                b'/' if self.rest.get(1) == Some(&b'/') => {
                    let end = self.rest.iter().position(|&b| b == b'\n').unwrap_or(self.rest.len());
                    self.rest = &self.rest[end..];
                }
                // A condition such as [$X360]
                b'[' => {
                    let end = self.rest.iter().position(|&b| b == b']' || b == b'\n');
                    self.rest = &self.rest[end.map_or(self.rest.len(), |end| end + 1)..];
                }
                b'{' => {
                    self.rest = &self.rest[1..];
                    return Some(Token::Open);
                }
                b'}' => {
                    self.rest = &self.rest[1..];
                    return Some(Token::Close);
                }
                b'"' => {
                    let text = &self.rest[1..];
                    let end = text.iter().position(|&b| b == b'"').unwrap_or(text.len());
                    self.rest = text.get(end + 1..).unwrap_or(&[]);
                    return Some(Token::Text(String::from_utf8_lossy(&text[..end]).into_owned()));
                }
                _ => {
                    let end = self
                        .rest
                        .iter()
                        .position(|b| {
                            b.is_ascii_whitespace() || matches!(b, b'{' | b'}' | b'"' | 0)
                        })
                        .unwrap_or(self.rest.len());
                    let text = String::from_utf8_lossy(&self.rest[..end]).into_owned();
                    self.rest = &self.rest[end..];
                    return Some(Token::Text(text));
                }
            }
        }
    }
}

/// Reads what can be read; a broken tail is dropped, as the engine does.
pub fn parse(text: &[u8]) -> Vec<(String, Value)> {
    block(&mut Tokens { rest: text }, 0)
}

fn block(tokens: &mut Tokens, depth: usize) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    while let Some(token) = tokens.next() {
        let Token::Text(key) = token else { if token == Token::Close { break } else { continue } };
        let value = match tokens.next() {
            Some(Token::Text(text)) => Value::Text(text),
            Some(Token::Open) if depth < DEEPEST => Value::Block(block(tokens, depth + 1)),
            _ => break,
        };
        out.push((key.to_ascii_lowercase(), value));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quoted_bare_and_nested() {
        let read = parse(b"LightmappedGeneric { // note\n \"$BaseTexture\" \"a/b c\" $alpha .5 \"Proxies\" { } }");
        let Value::Block(inner) = &read[0].1 else { panic!() };
        assert_eq!(read[0].0, "lightmappedgeneric");
        assert_eq!(inner[0], ("$basetexture".into(), Value::Text("a/b c".into())));
        assert_eq!(inner[1], ("$alpha".into(), Value::Text(".5".into())));
        assert_eq!(inner[2], ("proxies".into(), Value::Block(vec![])));
    }

    #[test]
    fn broken_text_does_not_hang() {
        parse(&b"{".repeat(100_000));
        parse(&b"a {".repeat(100_000));
        parse(b"\"unclosed");
    }
}
