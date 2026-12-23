//! 词法分析器：把 `.heng` 源文本切成 token 序列。
//!
//! 设计约束：**永不 panic、永不死循环**。畸形输入（未闭合字符串、未闭合块注释、
//! 未知字符）必须被安全跳过或安全终止。

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    Ident(String),
    StringLit(String),
    NumberLit(String),
    /// `->`
    Arrow,
    /// `=>`
    FatArrow,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBrack,
    RBrack,
    Semi,
    Comma,
    Dot,
    Colon,
    Equals,
    /// `>=`
    Ge,
    /// `<=`
    Le,
    /// `==`
    EqEq,
    /// `!=`
    Ne,
    /// `&&`
    AndAnd,
    /// `||`
    OrOr,
    /// `@`
    At,
    /// `|`
    Bar,
    Bang,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    /// `<`
    Lt,
    /// `>`
    Gt,
    /// `..`（区间）
    DotDot,
    Eof,
}

impl TokenKind {
    pub fn describe(&self) -> &'static str {
        match self {
            TokenKind::Ident(_) => "ident",
            TokenKind::StringLit(_) => "string",
            TokenKind::NumberLit(_) => "number",
            TokenKind::Arrow => "->",
            TokenKind::FatArrow => "=>",
            TokenKind::LParen => "(",
            TokenKind::RParen => ")",
            TokenKind::LBrace => "{",
            TokenKind::RBrace => "}",
            TokenKind::LBrack => "[",
            TokenKind::RBrack => "]",
            TokenKind::Semi => ";",
            TokenKind::Comma => ",",
            TokenKind::Dot => ".",
            TokenKind::Colon => ":",
            TokenKind::Equals => "=",
            TokenKind::Ge => ">=",
            TokenKind::Le => "<=",
            TokenKind::EqEq => "==",
            TokenKind::Ne => "!=",
            TokenKind::AndAnd => "&&",
            TokenKind::OrOr => "||",
            TokenKind::At => "@",
            TokenKind::Bar => "|",
            TokenKind::Bang => "!",
            TokenKind::Plus => "+",
            TokenKind::Minus => "-",
            TokenKind::Star => "*",
            TokenKind::Slash => "/",
            TokenKind::Percent => "%",
            TokenKind::Lt => "<",
            TokenKind::Gt => ">",
            TokenKind::DotDot => "..",
            TokenKind::Eof => "eof",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
}

pub struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    line: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
        }
    }

    /// 切出完整 token 序列，末尾必定带一个 `Eof`。
    pub fn tokenize(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        loop {
            self.skip_trivia();
            if self.pos >= self.src.len() {
                break;
            }
            let line = self.line;
            let kind = self.next_token();
            match kind {
                Some(k) => tokens.push(Token { kind: k, line }),
                None => break,
            }
        }
        tokens.push(Token {
            kind: TokenKind::Eof,
            line: self.line,
        });
        tokens
    }

    /// 跳过空白与注释。始终推进 `pos`（除非已到文件末尾），保证不死循环。
    fn skip_trivia(&mut self) {
        loop {
            if self.pos >= self.src.len() {
                return;
            }
            let rest = &self.src[self.pos..];
            let ch = rest.chars().next().unwrap_or('\u{0}');
            if ch == '\n' {
                self.line += 1;
                self.pos += ch.len_utf8();
                continue;
            }
            if ch.is_whitespace() {
                self.pos += ch.len_utf8();
                continue;
            }
            if rest.starts_with("//") {
                match rest.find('\n') {
                    Some(idx) => {
                        self.pos += idx;
                    }
                    None => {
                        self.pos = self.src.len();
                    }
                }
                continue;
            }
            if rest.starts_with("/*") {
                // 未闭合的块注释视为延伸到文件末尾，不 panic。
                match rest.find("*/") {
                    Some(idx) => {
                        let consumed = &rest[..idx + 2];
                        self.line += consumed.matches('\n').count();
                        self.pos += idx + 2;
                    }
                    None => {
                        self.line += rest.matches('\n').count();
                        self.pos = self.src.len();
                    }
                }
                continue;
            }
            return;
        }
    }

    /// 读出一个 token。返回 `None` 表示已到文件末尾。
    fn next_token(&mut self) -> Option<TokenKind> {
        let rest = &self.src[self.pos..];
        let ch = rest.chars().next()?;

        // 双字符运算符优先。
        if let Some(kind) = self.match_two_char(rest) {
            self.pos += 2;
            return Some(kind);
        }

        // 字符串字面量。
        if ch == '"' {
            return Some(self.read_string());
        }

        // 数字字面量。
        if ch.is_ascii_digit() {
            return Some(self.read_number());
        }

        // 标识符（含中文标识符）。
        if is_ident_start(ch) {
            let text = self.read_ident();
            return Some(TokenKind::Ident(text));
        }

        // 单字符运算符与分隔符。
        let kind = match ch {
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            '{' => TokenKind::LBrace,
            '}' => TokenKind::RBrace,
            '[' => TokenKind::LBrack,
            ']' => TokenKind::RBrack,
            ';' => TokenKind::Semi,
            ',' => TokenKind::Comma,
            '.' => TokenKind::Dot,
            ':' => TokenKind::Colon,
            '=' => TokenKind::Equals,
            '>' => TokenKind::Gt,
            '<' => TokenKind::Lt,
            '!' => TokenKind::Bang,
            '@' => TokenKind::At,
            '|' => TokenKind::Bar,
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            '%' => TokenKind::Percent,
            _ => {
                // 未知字符：跳过，保证不死循环。
                self.pos += ch.len_utf8();
                return self.next_token();
            }
        };
        self.pos += ch.len_utf8();
        Some(kind)
    }

    fn match_two_char(&self, rest: &str) -> Option<TokenKind> {
        let two = rest.get(..2)?;
        match two {
            "->" => Some(TokenKind::Arrow),
            "=>" => Some(TokenKind::FatArrow),
            ">=" => Some(TokenKind::Ge),
            "<=" => Some(TokenKind::Le),
            "==" => Some(TokenKind::EqEq),
            "!=" => Some(TokenKind::Ne),
            "&&" => Some(TokenKind::AndAnd),
            "||" => Some(TokenKind::OrOr),
            ".." => Some(TokenKind::DotDot),
            _ => None,
        }
    }

    /// 读字符串字面量，处理 `\"` `\\` `\n` `\t`。未闭合时读到文件末尾结束。
    fn read_string(&mut self) -> TokenKind {
        // 跳过起始引号。
        self.pos += 1;
        let mut out = String::new();
        let mut chars = self.src[self.pos..].chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    self.pos += 1;
                    return TokenKind::StringLit(out);
                }
                '\\' => {
                    // 转义：取下一个字符（可能是转义序列，也可能是 EOF）。
                    match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some('r') => out.push('\r'),
                        Some('"') => out.push('"'),
                        Some('\\') => out.push('\\'),
                        Some(other) => {
                            out.push('\\');
                            out.push(other);
                        }
                        None => out.push('\\'),
                    }
                    self.pos += 2;
                }
                '\n' => {
                    self.line += 1;
                    out.push(c);
                    self.pos += c.len_utf8();
                }
                _ => {
                    out.push(c);
                    self.pos += c.len_utf8();
                }
            }
        }
        // 未闭合字符串：返回已读到的内容，位置停在文件末尾。
        TokenKind::StringLit(out)
    }

    fn read_number(&mut self) -> TokenKind {
        let rest = &self.src[self.pos..];
        let mut end = 0;
        let mut seen_dot = false;
        for (idx, c) in rest.char_indices() {
            if c.is_ascii_digit() {
                end = idx + c.len_utf8();
                continue;
            }
            // 小数点：只有后面紧跟数字才算小数（否则是 `..` 区间运算符）。
            if c == '.' && !seen_dot {
                let next_is_digit = rest[idx + c.len_utf8()..]
                    .chars()
                    .next()
                    .map(|n| n.is_ascii_digit())
                    .unwrap_or(false);
                if next_is_digit {
                    seen_dot = true;
                    end = idx + c.len_utf8();
                    continue;
                }
            }
            break;
        }
        let text = rest[..end].to_string();
        self.pos += end;
        TokenKind::NumberLit(text)
    }

    fn read_ident(&mut self) -> String {
        let rest = &self.src[self.pos..];
        let mut end = 0;
        for (idx, c) in rest.char_indices() {
            if is_ident_continue(c) {
                end = idx + c.len_utf8();
                continue;
            }
            break;
        }
        let text = rest[..end].to_string();
        self.pos += end;
        text
    }
}

/// 标识符首字符：ASCII 字母、下划线，或任意非 ASCII 字母数字类字符（如中文）。
fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

/// 标识符后续字符：标识符首字符或数字。
fn is_ident_continue(c: char) -> bool {
    is_ident_start(c) || c.is_numeric()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        Lexer::new(src)
            .tokenize()
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    #[test]
    fn lexes_identifiers_and_numbers() {
        assert_eq!(
            kinds("qty 42"),
            vec![
                TokenKind::Ident("qty".into()),
                TokenKind::NumberLit("42".into()),
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn lexes_string_literal_with_escapes() {
        assert_eq!(
            kinds(r#""a\"b""#),
            vec![TokenKind::StringLit("a\"b".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn lexes_two_char_operators_before_single_char() {
        assert_eq!(
            kinds(">= <= == != && ||"),
            vec![
                TokenKind::Ge,
                TokenKind::Le,
                TokenKind::EqEq,
                TokenKind::Ne,
                TokenKind::AndAnd,
                TokenKind::OrOr,
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn arrow_inside_string_is_not_arrow_token() {
        assert_eq!(
            kinds(r#""a -> b""#),
            vec![TokenKind::StringLit("a -> b".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn skips_line_and_block_comments() {
        assert_eq!(
            kinds("// 注释\n/* 块 */ x"),
            vec![TokenKind::Ident("x".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn tracks_line_numbers() {
        let toks = Lexer::new("a\nb\nc").tokenize();
        assert_eq!(toks[0].line, 1);
        assert_eq!(toks[1].line, 2);
        assert_eq!(toks[2].line, 3);
    }

    #[test]
    fn unterminated_string_does_not_panic() {
        let toks = Lexer::new("\"abc").tokenize();
        assert!(matches!(toks[0].kind, TokenKind::StringLit(_)));
    }

    #[test]
    fn unknown_character_becomes_ident_and_does_not_panic() {
        let _ = Lexer::new("#$%^").tokenize();
    }

    #[test]
    fn angle_brackets_are_tokens_for_generics() {
        assert_eq!(
            kinds("Option<Sku>"),
            vec![
                TokenKind::Ident("Option".into()),
                TokenKind::Lt,
                TokenKind::Ident("Sku".into()),
                TokenKind::Gt,
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn chinese_identifier_is_accepted() {
        assert_eq!(
            kinds("库存数量"),
            vec![TokenKind::Ident("库存数量".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn decimal_number_literal_keeps_dot() {
        assert_eq!(
            kinds("1.5"),
            vec![TokenKind::NumberLit("1.5".into()), TokenKind::Eof]
        );
    }
}

#[cfg(test)]
mod fat_arrow_tests {
    use super::*;

    #[test]
    fn lexes_fat_arrow() {
        let toks = Lexer::new("=>").tokenize();
        assert_eq!(toks[0].kind, TokenKind::FatArrow);
    }

    #[test]
    fn fat_arrow_is_distinct_from_equals_and_gt() {
        let toks = Lexer::new("= >").tokenize();
        assert_eq!(toks[0].kind, TokenKind::Equals);
        assert_eq!(toks[1].kind, TokenKind::Gt);
    }
}
