
``` rust
#[derive(Debug, Clone, PartialEq, Eq)]
enum Severity {
    Error,
    Warn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Diagnostic {
    code: &'static str,
    severity: Severity,
    rule: String,
    line: usize,
    message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TokenKind {
    Ident(String),
    StringLit(String),
    NumberLit(String),
    Arrow,  // ->
    LParen, // (
    RParen, // )
    LBrace, // {
    RBrace, // }
    LBrack, // [
    RBrack, // ]
    Semi,   // ;
    Comma,  // ,
    Dot,    // .
    Colon,  // :
    Equals, // =
    Eof,
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokenKind,
    line: usize,
}

struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    line: usize,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
        }
    }

    fn peek_char(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
        }
        Some(ch)
    }

    fn starts_with(&self, pat: &str) -> bool {
        self.src[self.pos..].starts_with(pat)
    }

    fn skip_whitespace_and_comments(&mut self) {
        loop {
            while let Some(ch) = self.peek_char() {
                if ch.is_whitespace() {
                    self.next_char();
                } else {
                    break;
                }
            }
            if self.starts_with("//") {
                while let Some(ch) = self.next_char() {
                    if ch == '\n' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }

    fn read_string(&mut self, start_line: usize) -> Token {
        self.next_char(); // '"'
        let mut buf = String::new();
        let mut escape = false;
        while let Some(ch) = self.next_char() {
            if escape {
                buf.push(ch);
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                break;
            } else {
                buf.push(ch);
            }
        }
        Token {
            kind: TokenKind::StringLit(buf),
            line: start_line,
        }
    }

    fn read_number(&mut self, start_line: usize) -> Token {
        let mut buf = String::new();
        while let Some(ch) = self.peek_char() {
            if ch.is_ascii_digit() || ch == '_' || ch == '.' {
                buf.push(ch);
                self.next_char();
            } else {
                break;
            }
        }
        Token {
            kind: TokenKind::NumberLit(buf),
            line: start_line,
        }
    }

    fn read_ident(&mut self, start_line: usize) -> Token {
        let mut buf = String::new();
        while let Some(ch) = self.peek_char() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                buf.push(ch);
                self.next_char();
            } else {
                break;
            }
        }
        Token {
            kind: TokenKind::Ident(buf),
            line: start_line,
        }
    }

    fn tokenize(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        loop {
            self.skip_whitespace_and_comments();
            let line = self.line;
            let Some(ch) = self.peek_char() else {
                tokens.push(Token {
                    kind: TokenKind::Eof,
                    line,
                });
                break;
            };

            if self.starts_with("->") {
                self.next_char();
                self.next_char();
                tokens.push(Token {
                    kind: TokenKind::Arrow,
                    line,
                });
            } else if ch == '"' {
                tokens.push(self.read_string(line));
            } else if ch.is_ascii_digit() {
                tokens.push(self.read_number(line));
            } else if ch.is_ascii_alphabetic() || ch == '_' {
                tokens.push(self.read_ident(line));
            } else {
                self.next_char();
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
                    _ => continue,
                };
                tokens.push(Token { kind, line });
            }
        }
        tokens
    }
}

#[derive(Debug, Clone)]
struct TransitionEdge {
    from: String,
    to: String,
    line: usize,
}

#[derive(Debug, Clone)]
struct StateDecl {
    name: String,
    transitions: Vec<TransitionEdge>,
}

#[derive(Debug, Clone)]
struct EffectDecl {
    kind: String,   // "read" | "write" | "emit"
    target: String, // e.g. "db.Sku" | "event.StockReserved"
    line: usize,
}

#[derive(Debug, Clone)]
struct TransitionCall {
    target_state: String,
    has_concurrency_guard: bool,
    line: usize,
}

#[derive(Debug, Clone)]
struct DbWriteCall {
    entity: String,
    method: String,
    line: usize,
}

#[derive(Debug, Clone)]
struct OutboxEnqueueCall {
    event_name: String,
    line: usize,
}

#[derive(Debug, Clone)]
struct TransactionBlock {
    has_direct_return: bool,
    has_on_abort: bool,
    line: usize,
}

#[derive(Debug, Clone, Default)]
struct IdempotencyDecl {
    has_key: bool,
    has_replay_previous: bool,
    line: usize,
    appeared_after_context_or_checks: bool,
}

#[derive(Debug, Clone)]
struct ContextBinding {
    name: String,
    expr_text: String,
    line: usize,
}

#[derive(Debug, Clone, Default)]
struct ContractDecl {
    has_err_ensures: bool,
    err_ensures_preserves_before: bool,
    after_refs: Vec<(String, usize)>, // (prefix_before_after, line)
}

#[derive(Debug, Clone)]
struct RuleDecl {
    name: String,
    line: usize,
    idempotency: Option<IdempotencyDecl>,
    context_bindings: Vec<ContextBinding>,
    contract: Option<ContractDecl>,
    effects: Vec<EffectDecl>,
    transitions: Vec<TransitionCall>,
    db_writes: Vec<DbWriteCall>,
    outbox_calls: Vec<OutboxEnqueueCall>,
    transactions: Vec<TransactionBlock>,
}

#[derive(Debug, Clone, Default)]
struct ProgramAst {
    states: Vec<StateDecl>,
    rules: Vec<RuleDecl>,
}

struct Parser {
    tokens: Vec<Token>,
    idx: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, idx: 0 }
    }

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.idx)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn bump(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.idx + 1 < self.tokens.len() {
            self.idx += 1;
        }
        tok
    }

    fn is_eof(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    fn expect_ident(&mut self) -> Option<(String, usize)> {
        let tok = self.peek().clone();
        if let TokenKind::Ident(name) = tok.kind {
            self.bump();
            Some((name, tok.line))
        } else {
            None
        }
    }

    fn collect_balanced_brace_tokens(&mut self) -> Vec<Token> {
        let mut collected = Vec::new();
        if !matches!(self.peek().kind, TokenKind::LBrace) {
            return collected;
        }
        self.bump(); // consume opening '{'
        let mut depth = 1usize;
        while !self.is_eof() && depth > 0 {
            let tok = self.bump();
            match tok.kind {
                TokenKind::LBrace => {
                    depth += 1;
                    collected.push(tok);
                }
                TokenKind::RBrace => {
                    depth -= 1;
                    if depth > 0 {
                        collected.push(tok);
                    }
                }
                _ => collected.push(tok),
            }
        }
        collected
    }

    fn parse_program(&mut self) -> ProgramAst {
        let mut ast = ProgramAst::default();
        while !self.is_eof() {
            match &self.peek().kind {
                TokenKind::Ident(kw) if kw == "state" => {
                    self.bump();
                    if let Some(st) = self.parse_state_decl() {
                        ast.states.push(st);
                    }
                }
                TokenKind::Ident(kw) if kw == "rule" => {
                    self.bump();
                    if let Some(rl) = self.parse_rule_decl() {
                        ast.rules.push(rl);
                    }
                }
                _ => {
                    self.bump();
                }
            }
        }
        ast
    }

    fn parse_state_decl(&mut self) -> Option<StateDecl> {
        let (name, _) = self.expect_ident()?;
        if !matches!(self.peek().kind, TokenKind::LBrace) {
            return None;
        }
        let body_tokens = self.collect_balanced_brace_tokens();
        let mut sub = Parser::new(body_tokens);
        let mut transitions = Vec::new();
        while !sub.is_eof() {
            if let TokenKind::Ident(kw) = &sub.peek().kind {
                if kw == "transitions" {
                    sub.bump();
                    let tr_tokens = sub.collect_balanced_brace_tokens();
                    transitions.extend(Parser::parse_transitions_from_tokens(tr_tokens));
                    continue;
                }
            }
            sub.bump();
        }
        Some(StateDecl { name, transitions })
    }

    fn parse_transitions_from_tokens(tokens: Vec<Token>) -> Vec<TransitionEdge> {
        let mut p = Parser::new(tokens);
        let mut edges = Vec::new();
        while !p.is_eof() {
            let Some((from, line)) = p.expect_ident() else {
                p.bump();
                continue;
            };
            if matches!(p.peek().kind, TokenKind::Arrow) {
                p.bump();
                if let Some((to, _)) = p.expect_ident() {
                    edges.push(TransitionEdge { from, to, line });
                }
            }
            if matches!(p.peek().kind, TokenKind::Semi) {
                p.bump();
            }
        }
        edges
    }

    fn parse_rule_decl(&mut self) -> Option<RuleDecl> {
        let (name, line) = self.expect_ident()?;
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::LBrace) {
            self.bump();
        }
        if !matches!(self.peek().kind, TokenKind::LBrace) {
            return None;
        }

        let rule_body_tokens = self.collect_balanced_brace_tokens();

        // 先扫描顶层块关键字的出现行号，用于判断 idempotency 是否晚于 context/checks
        let mut first_ctx_or_check_line: Option<usize> = None;
        let mut idempotency: Option<IdempotencyDecl> = None;
        let mut context_bindings: Vec<ContextBinding> = Vec::new();
        let mut contract: Option<ContractDecl> = None;
        let mut effects: Vec<EffectDecl> = Vec::new();
        let mut transitions: Vec<TransitionCall> = Vec::new();
        let mut db_writes: Vec<DbWriteCall> = Vec::new();
        let mut outbox_calls: Vec<OutboxEnqueueCall> = Vec::new();
        let mut transactions: Vec<TransactionBlock> = Vec::new();

        let mut p = Parser::new(rule_body_tokens);
        while !p.is_eof() {
            let tok = p.peek().clone();
            if let TokenKind::Ident(kw) = &tok.kind {
                match kw.as_str() {
                    "context" | "checks" => {
                        let kw_line = tok.line;
                        first_ctx_or_check_line = Some(match first_ctx_or_check_line {
                            Some(prev) => prev.min(kw_line),
                            None => kw_line,
                        });
                        if kw == "context" {
                            p.bump();
                            let ctx_tokens = p.collect_balanced_brace_tokens();
                            context_bindings.extend(Parser::parse_context_bindings(ctx_tokens));
                            continue;
                        }
                    }
                    "idempotency" => {
                        let idem_line = tok.line;
                        p.bump();
                        let idem_tokens = p.collect_balanced_brace_tokens();
                        let mut decl = Parser::parse_idempotency_block(&idem_tokens, idem_line);
                        if let Some(ctx_line) = first_ctx_or_check_line {
                            if idem_line > ctx_line {
                                decl.appeared_after_context_or_checks = true;
                            }
                        }
                        idempotency = Some(decl);
                        continue;
                    }
                    "contract" => {
                        p.bump();
                        let ct_tokens = p.collect_balanced_brace_tokens();
                        contract = Some(Parser::parse_contract_block(&ct_tokens));
                        continue;
                    }
                    "effects" => {
                        p.bump();
                        let eff_tokens = p.collect_balanced_brace_tokens();
                        effects.extend(Parser::parse_effects_from_tokens(eff_tokens));
                        continue;
                    }
                    "impl" => {
                        p.bump();
                        while !p.is_eof() && !matches!(p.peek().kind, TokenKind::LBrace) {
                            if matches!(p.peek().kind, TokenKind::RBrace) {
                                break;
                            }
                            p.bump();
                        }
                        if matches!(p.peek().kind, TokenKind::LBrace) {
                            let impl_tokens = p.collect_balanced_brace_tokens();
                            let mut ip = Parser::new(impl_tokens);
                            ip.parse_impl_tokens(
                                &mut transitions,
                                &mut db_writes,
                                &mut outbox_calls,
                                &mut transactions,
                            );
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            p.bump();
        }

        // 若 idempotency 出现在 context/checks 之后，兜底修正 appeared_after_context_or_checks
        if let (Some(idem), Some(ctx_line)) = (&mut idempotency, first_ctx_or_check_line) {
            if idem.line > ctx_line {
                idem.appeared_after_context_or_checks = true;
            }
        }

        Some(RuleDecl {
            name,
            line,
            idempotency,
            context_bindings,
            contract,
            effects,
            transitions,
            db_writes,
            outbox_calls,
            transactions,
        })
    }

    fn parse_idempotency_block(tokens: &[Token], line: usize) -> IdempotencyDecl {
        let mut has_key = false;
        let mut has_replay_previous = false;
        for tok in tokens {
            if let TokenKind::Ident(s) = &tok.kind {
                if s == "key" {
                    has_key = true;
                } else if s == "return_previous_result" {
                    has_replay_previous = true;
                }
            }
        }
        IdempotencyDecl {
            has_key,
            has_replay_previous,
            line,
            appeared_after_context_or_checks: false,
        }
    }

    fn parse_context_bindings(tokens: Vec<Token>) -> Vec<ContextBinding> {
        let mut bindings = Vec::new();
        let mut i = 0usize;
        while i < tokens.len() {
            let bind_line = tokens[i].line;
            if let TokenKind::Ident(name) = &tokens[i].kind {
                // 查找本语句中 '=' 之后的表达式直到 ';'
                let mut eq_idx = None;
                let mut semi_idx = None;
                let mut j = i + 1;
                while j < tokens.len() {
                    match tokens[j].kind {
                        TokenKind::Equals if eq_idx.is_none() => eq_idx = Some(j),
                        TokenKind::Semi => {
                            semi_idx = Some(j);
                            break;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if let (Some(eq), Some(semi)) = (eq_idx, semi_idx) {
                    let expr_text = tokens_to_expr_string(&tokens[eq + 1..semi]);
                    bindings.push(ContextBinding {
                        name: name.clone(),
                        expr_text,
                        line: bind_line,
                    });
                    i = semi + 1;
                    continue;
                }
            }
            i += 1;
        }
        bindings
    }

    fn parse_contract_block(tokens: &[Token]) -> ContractDecl {
        let mut decl = ContractDecl::default();
        for (idx, tok) in tokens.iter().enumerate() {
            if let TokenKind::Ident(ident) = &tok.kind {
                if let Some(prefix) = ident.strip_suffix("_after") {
                    if !prefix.is_empty() {
                        decl.after_refs.push((prefix.to_string(), tok.line));
                    }
                }
                if ident.ends_with("_before") || ident == "old" {
                    decl.err_ensures_preserves_before = true;
                }
                if ident == "is_err" && idx >= 2 {
                    let prev2 = &tokens[idx - 2].kind;
                    let prev1 = &tokens[idx - 1].kind;
                    if matches!(prev2, TokenKind::Ident(r) if r == "result")
                        && matches!(prev1, TokenKind::Dot)
                    {
                        decl.has_err_ensures = true;
                    }
                }
            }
        }
        decl
    }

    fn parse_effects_from_tokens(tokens: Vec<Token>) -> Vec<EffectDecl> {
        let mut p = Parser::new(tokens);
        let mut list = Vec::new();
        while !p.is_eof() {
            let tok = p.peek().clone();
            if let TokenKind::Ident(kind) = tok.kind {
                if matches!(kind.as_str(), "read" | "write" | "emit") {
                    p.bump();
                    if matches!(p.peek().kind, TokenKind::LParen) {
                        p.bump();
                        let target = p.read_dotted_ident();
                        list.push(EffectDecl {
                            kind,
                            target,
                            line: tok.line,
                        });
                        let mut p_depth = 1usize;
                        while !p.is_eof() && p_depth > 0 {
                            match p.bump().kind {
                                TokenKind::LParen => p_depth += 1,
                                TokenKind::RParen => p_depth -= 1,
                                _ => {}
                            }
                        }
                        continue;
                    }
                }
            }
            p.bump();
        }
        list
    }

    fn read_dotted_ident(&mut self) -> String {
        let mut parts = Vec::new();
        if let Some((first, _)) = self.expect_ident() {
            parts.push(first);
            while matches!(self.peek().kind, TokenKind::Dot) {
                self.bump();
                if let Some((seg, _)) = self.expect_ident() {
                    parts.push(seg);
                } else {
                    break;
                }
            }
        }
        parts.join(".")
    }

    fn parse_impl_tokens(
        &mut self,
        transitions: &mut Vec<TransitionCall>,
        db_writes: &mut Vec<DbWriteCall>,
        outbox_calls: &mut Vec<OutboxEnqueueCall>,
        transactions: &mut Vec<TransactionBlock>,
    ) {
        while !self.is_eof() {
            let tok = self.peek().clone();
            if let TokenKind::Ident(kw) = &tok.kind {
                match kw.as_str() {
                    "transaction" => {
                        let tx_line = tok.line;
                        self.bump();
                        if matches!(self.peek().kind, TokenKind::LBrace) {
                            let tx_tokens = self.collect_balanced_brace_tokens();
                            let mut tp = Parser::new(tx_tokens);
                            let (tx_tr, tx_db, tx_outbox, has_ret) = tp.scan_tx_tokens();
                            transitions.extend(tx_tr);
                            db_writes.extend(tx_db);
                            outbox_calls.extend(tx_outbox);

                            let has_on_abort = if let TokenKind::Ident(next_kw) = &self.peek().kind {
                                if next_kw == "on_abort" {
                                    self.bump();
                                    self.skip_paren_and_brace_if_present();
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            };

                            transactions.push(TransactionBlock {
                                has_direct_return: has_ret,
                                has_on_abort,
                                line: tx_line,
                            });
                            continue;
                        }
                    }
                    "transition" => {
                        let line = tok.line;
                        self.bump();
                        if let Some(call) = self.parse_transition_call(line) {
                            transitions.push(call);
                        }
                        continue;
                    }
                    "db" => {
                        let line = tok.line;
                        if let Some(write_call) = self.try_parse_db_write(line) {
                            db_writes.push(write_call);
                            continue;
                        }
                    }
                    "outbox" => {
                        let line = tok.line;
                        if let Some(ev_call) = self.try_parse_outbox_enqueue(line) {
                            outbox_calls.push(ev_call);
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            self.bump();
        }
    }

    fn scan_tx_tokens(
        &mut self,
    ) -> (
        Vec<TransitionCall>,
        Vec<DbWriteCall>,
        Vec<OutboxEnqueueCall>,
        bool,
    ) {
        let mut transitions = Vec::new();
        let mut db_writes = Vec::new();
        let mut outbox_calls = Vec::new();
        let mut has_direct_return = false;

        while !self.is_eof() {
            let tok = self.peek().clone();
            if let TokenKind::Ident(kw) = &tok.kind {
                match kw.as_str() {
                    "return" => {
                        has_direct_return = true;
                        self.bump();
                        continue;
                    }
                    "transition" => {
                        let line = tok.line;
                        self.bump();
                        if let Some(call) = self.parse_transition_call(line) {
                            transitions.push(call);
                        }
                        continue;
                    }
                    "db" => {
                        let line = tok.line;
                        if let Some(write_call) = self.try_parse_db_write(line) {
                            db_writes.push(write_call);
                            continue;
                        }
                    }
                    "outbox" => {
                        let line = tok.line;
                        if let Some(ev_call) = self.try_parse_outbox_enqueue(line) {
                            outbox_calls.push(ev_call);
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            self.bump();
        }

        (transitions, db_writes, outbox_calls, has_direct_return)
    }

    fn skip_paren_and_brace_if_present(&mut self) {
        if matches!(self.peek().kind, TokenKind::LParen) {
            let mut p_depth = 0usize;
            while !self.is_eof() {
                match self.bump().kind {
                    TokenKind::LParen => p_depth += 1,
                    TokenKind::RParen => {
                        p_depth -= 1;
                        if p_depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        if matches!(self.peek().kind, TokenKind::LBrace) {
            let mut b_depth = 0usize;
            while !self.is_eof() {
                match self.bump().kind {
                    TokenKind::LBrace => b_depth += 1,
                    TokenKind::RBrace => {
                        b_depth -= 1;
                        if b_depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn parse_transition_call(&mut self, line: usize) -> Option<TransitionCall> {
        if !matches!(self.peek().kind, TokenKind::LParen) {
            return None;
        }
        self.bump();

        let mut arg_index = 0usize;
        let mut target_state = String::new();
        let mut has_concurrency_guard = false;
        let mut depth = 1usize;

        while !self.is_eof() && depth > 0 {
            match self.peek().kind.clone() {
                TokenKind::LParen => {
                    depth += 1;
                    self.bump();
                }
                TokenKind::RParen => {
                    depth -= 1;
                    self.bump();
                    if depth == 0 {
                        break;
                    }
                }
                TokenKind::Comma if depth == 1 => {
                    arg_index += 1;
                    self.bump();
                }
                TokenKind::Ident(id) => {
                    if depth == 1
                        && arg_index == 1
                        && matches!(
                            self.tokens.get(self.idx + 1).map(|t| &t.kind),
                            Some(TokenKind::Comma) | Some(TokenKind::RParen)
                        )
                    {
                        target_state = id.clone();
                    }
                    if matches!(id.as_str(), "expected_version" | "when") {
                        has_concurrency_guard = true;
                    }
                    self.bump();
                }
                _ => {
                    self.bump();
                }
            }
        }

        Some(TransitionCall {
            target_state,
            has_concurrency_guard,
            line,
        })
    }

    fn try_parse_db_write(&mut self, line: usize) -> Option<DbWriteCall> {
        if self.idx + 4 >= self.tokens.len() {
            return None;
        }
        let TokenKind::Ident(entity) = &self.tokens[self.idx + 2].kind else {
            return None;
        };
        let TokenKind::Dot = &self.tokens[self.idx + 3].kind else {
            return None;
        };
        let TokenKind::Ident(method) = &self.tokens[self.idx + 4].kind else {
            return None;
        };
        let TokenKind::LParen = &self.tokens[self.idx + 5].kind else {
            return None;
        };

        let is_write = method == "insert"
            || method == "update"
            || method == "delete"
            || method.starts_with("set_");
        if !is_write {
            return None;
        }

        let res = DbWriteCall {
            entity: entity.clone(),
            method: method.clone(),
            line,
        };
        self.idx += 6;
        Some(res)
    }

    fn try_parse_outbox_enqueue(&mut self, line: usize) -> Option<OutboxEnqueueCall> {
        if self.idx + 3 >= self.tokens.len() {
            return None;
        }
        let TokenKind::Dot = &self.tokens[self.idx + 1].kind else {
            return None;
        };
        let TokenKind::Ident(fn_name) = &self.tokens[self.idx + 2].kind else {
            return None;
        };
        if fn_name != "enqueue" {
            return None;
        }
        let TokenKind::LParen = &self.tokens[self.idx + 3].kind else {
            return None;
        };

        self.idx += 4;
        let mut ev = self.read_dotted_ident();
        if let Some(stripped) = ev.strip_prefix("event.") {
            ev = stripped.to_string();
        }
        Some(OutboxEnqueueCall {
            event_name: ev,
            line,
        })
    }
}

fn tokens_to_expr_string(tokens: &[Token]) -> String {
    let mut out = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        let piece = match &tok.kind {
            TokenKind::Ident(s) | TokenKind::NumberLit(s) => s.clone(),
            TokenKind::StringLit(s) => format!("\"{s}\""),
            TokenKind::Arrow => "->".to_string(),
            TokenKind::LParen => "(".to_string(),
            TokenKind::RParen => ")".to_string(),
            TokenKind::LBrace => "{".to_string(),
            TokenKind::RBrace => "}".to_string(),
            TokenKind::LBrack => "[".to_string(),
            TokenKind::RBrack => "]".to_string(),
            TokenKind::Semi => ";".to_string(),
            TokenKind::Comma => ", ".to_string(),
            TokenKind::Dot => ".".to_string(),
            TokenKind::Colon => ":".to_string(),
            TokenKind::Equals => "=".to_string(),
            TokenKind::Eof => String::new(),
        };
        if idx > 0 {
            let need_space = matches!(
                tok.kind,
                TokenKind::Ident(_) | TokenKind::NumberLit(_) | TokenKind::StringLit(_)
            ) && matches!(
                tokens[idx - 1].kind,
                TokenKind::Ident(_) | TokenKind::NumberLit(_) | TokenKind::Colon | TokenKind::Comma
            );
            if need_space {
                out.push(' ');
            }
        }
        out.push_str(&piece);
    }
    out
}

fn check_contract_and_idempotency(rule: &RuleDecl, diags: &mut Vec<Diagnostic>) {
    // 1. context 只读与副作用检查 (E402)
    for binding in &rule.context_bindings {
        let forbidden = [
            "get_or_init",
            ".insert(",
            ".update(",
            ".delete(",
            ".set_",
        ];
        if forbidden.iter().any(|pat| binding.expr_text.contains(pat)) {
            diags.push(Diagnostic {
                code: "E402_CONTEXT_SIDE_EFFECT",
                severity: Severity::Error,
                rule: rule.name.clone(),
                line: binding.line,
                message: format!(
                    "context 绑定 '{}' 包含写或初始化副作用（{}），context 必须只读",
                    binding.name, binding.expr_text
                ),
            });
        }
    }

    // 2. 幂等声明与执行顺序检查 (E403)
    if let Some(idem) = &rule.idempotency {
        if idem.has_replay_previous && !idem.has_key {
            diags.push(Diagnostic {
                code: "E403_IDEMPOTENCY_ORDER",
                severity: Severity::Error,
                rule: rule.name.clone(),
                line: idem.line,
                message: "idempotency 声明了 return_previous_result 但缺少 key".to_string(),
            });
        }
        if idem.has_replay_previous && idem.appeared_after_context_or_checks {
            diags.push(Diagnostic {
                code: "E403_IDEMPOTENCY_ORDER",
                severity: Severity::Error,
                rule: rule.name.clone(),
                line: idem.line,
                message: "幂等重放（return_previous_result）必须在 context 和 checks 之前生效".to_string(),
            });
        }
    }

    // 3. ensures 中的 *_after 快照来源与失败状态守恒检查 (E405 / E401)
    if let Some(ct) = &rule.contract {
        let written_entities: Vec<String> = rule
            .effects
            .iter()
            .filter(|e| e.kind == "write")
            .map(|e| {
                e.target
                    .split('.')
                    .last()
                    .unwrap_or("")
                    .to_lowercase()
            })
            .collect();

        for (prefix, line) in &ct.after_refs {
            let norm = prefix.to_lowercase();
            let matched = written_entities.iter().any(|ent| {
                ent == &norm
                    || (norm == "res" && ent.contains("reservation"))
                    || norm.starts_with(ent)
                    || ent.starts_with(&norm)
            });
            if !matched {
                diags.push(Diagnostic {
                    code: "E405_AFTER_SNAPSHOT_MISSING",
                    severity: Severity::Error,
                    rule: rule.name.clone(),
                    line: *line,
                    message: format!(
                        "ensures 引用了 '{prefix}_after'，但 effects 中未声明对应的 write 目标（当前 write 实体: {written_entities:?}）"
                    ),
                });
            }
        }

        if ct.has_err_ensures && !ct.err_ensures_preserves_before {
            diags.push(Diagnostic {
                code: "E401_CONTRACT_UNVERIFIABLE",
                severity: Severity::Error,
                rule: rule.name.clone(),
                line: rule.line,
                message: "ensures 约束了 result.is_err()，但未关联 *_before 或 old 快照".to_string(),
            });
        }
    }
}

fn check_program(source: &str) -> Vec<Diagnostic> {
    let mut lexer = Lexer::new(source);
    let tokens = lexer.tokenize();
    let mut parser = Parser::new(tokens);
    let ast = parser.parse_program();

    let allowed_targets: Vec<String> = ast
        .states
        .iter()
        .flat_map(|s| s.transitions.iter().map(|t| t.to.clone()))
        .collect();

    let mut diags = Vec::new();

    for rule in &ast.rules {
        for tr in &rule.transitions {
            if !tr.target_state.is_empty()
                && !allowed_targets.is_empty()
                && !allowed_targets.iter().any(|t| t == &tr.target_state)
            {
                diags.push(Diagnostic {
                    code: "E101_INVALID_TRANSITION",
                    severity: Severity::Error,
                    rule: rule.name.clone(),
                    line: tr.line,
                    message: format!(
                        "目标状态 '{}' 不在声明的合法跃迁目标 {:?} 中",
                        tr.target_state, allowed_targets
                    ),
                });
            }
            if !tr.has_concurrency_guard {
                diags.push(Diagnostic {
                    code: "W102_MISSING_CONCURRENCY_GUARD",
                    severity: Severity::Warn,
                    rule: rule.name.clone(),
                    line: tr.line,
                    message: "transition 缺少 expected_version 或 when 并发守卫".to_string(),
                });
            }
        }

        for wr in &rule.db_writes {
            let expected_target = format!("db.{}", wr.entity);
            let declared = rule
                .effects
                .iter()
                .any(|e| e.kind == "write" && e.target == expected_target);
            if !declared {
                diags.push(Diagnostic {
                    code: "E201_UNDECLARED_EFFECT",
                    severity: Severity::Error,
                    rule: rule.name.clone(),
                    line: wr.line,
                    message: format!(
                        "写操作 db.{}.{}() 未在 effects 中声明 write({})",
                        wr.entity, wr.method, expected_target
                    ),
                });
            }
            if wr.method.contains("all") || wr.method.contains("many") {
                diags.push(Diagnostic {
                    code: "E202_EFFECT_SCOPE_EXCEEDED",
                    severity: Severity::Error,
                    rule: rule.name.clone(),
                    line: wr.line,
                    message: format!("方法 '{}' 可能超出单行写范围", wr.method),
                });
            }
        }

        for ob in &rule.outbox_calls {
            let declared = rule.effects.iter().any(|e| {
                e.kind == "emit"
                    && (e.target == format!("event.{}", ob.event_name) || e.target == ob.event_name)
            });
            if !declared && !ob.event_name.is_empty() {
                diags.push(Diagnostic {
                    code: "E201_UNDECLARED_EFFECT",
                    severity: Severity::Error,
                    rule: rule.name.clone(),
                    line: ob.line,
                    message: format!(
                        "outbox 事件 '{}' 未在 effects 中声明 emit(event.{})",
                        ob.event_name, ob.event_name
                    ),
                });
            }
        }

        for tx in &rule.transactions {
            if tx.has_direct_return {
                diags.push(Diagnostic {
                    code: "E301_UNSAFE_TRANSACTION_EXIT",
                    severity: Severity::Error,
                    rule: rule.name.clone(),
                    line: tx.line,
                    message: "transaction 块内禁止直接使用 return，请改用 raise 触发回滚".to_string(),
                });
            }
            if !tx.has_on_abort {
                diags.push(Diagnostic {
                    code: "E301_UNSAFE_TRANSACTION_EXIT",
                    severity: Severity::Error,
                    rule: rule.name.clone(),
                    line: tx.line,
                    message: "transaction 块缺少 on_abort 回滚出口".to_string(),
                });
            }
        }

        check_contract_and_idempotency(rule, &mut diags);
    }

    diags
}

fn main() {
    let sample = r#"
        state ReservationStatus {
            transitions {
                Pending -> Reserved;
            }
        }

        rule ReserveStock(sku_id: SkuId, order_id: OrderId, qty: Quantity): Result<ReservationStatus, ReserveError> {
            idempotency {
                key: (order_id, sku_id);
                replay: return_previous_result;
            }

            context {
                sku_before = db.Sku.get(sku_id);
                res_before = db.StockReservation.get(order_id, sku_id);
            }

            contract {
                ensures(result.is_ok() implies sku_after.unwrap().available_qty == sku_before.unwrap().available_qty - qty);
                ensures(result.is_err() implies sku_after.map(|s| s.available_qty) == sku_before.map(|s| s.available_qty));
            }

            effects {
                write(db.Sku, by: sku_id, max_rows: 1, versioned);
                write(db.StockReservation, by: (order_id, sku_id), max_rows: 1, versioned);
                emit(event.StockReserved(order_id, sku_id, qty), delivery: outbox);
            }

            impl @ai {
                transaction {
                    db.Sku.set_available(id: sku_id, expected_version: sku.version)
                        or raise ReserveError.Conflict;
                    outbox.enqueue(event.StockReserved(order_id, sku_id, qty))
                        or raise ReserveError.OutboxFailed;
                } on_abort(err) {
                    return Err(err);
                }
                transition(res.status, Reserved, expected_version: res.version);
            }
        }
    "#;

    let diags = check_program(sample);
    println!("诊断总数: {}", diags.len());
    for d in diags {
        println!(
            "[line {}] [{:?}] {} ({}): {}",
            d.line, d.severity, d.code, d.rule, d.message
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_rule_with_snapshot_and_idempotency_passes() {
        let src = r#"
            state ReservationStatus {
                transitions {
                    Pending -> Reserved;
                }
            }
            rule ReserveStock() {
                idempotency {
                    key: (order_id, sku_id);
                    replay: return_previous_result;
                }
                context {
                    sku_before = db.Sku.get(sku_id);
                }
                contract {
                    ensures(result.is_ok() implies sku_after.unwrap().available_qty == sku_before.unwrap().available_qty - qty);
                    ensures(result.is_err() implies sku_after.map(|s| s.available_qty) == sku_before.map(|s| s.available_qty));
                }
                effects {
                    write(db.Sku, by: sku_id, max_rows: 1);
                    emit(event.StockReserved, delivery: outbox);
                }
                impl @ai {
                    transaction {
                        db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
                        outbox.enqueue(event.StockReserved(order_id)) or raise ReserveError.OutboxFailed;
                    } on_abort(err) {
                        return Err(err);
                    }
                    transition(res.status, Reserved, expected_version: res.version);
                }
            }
        "#;
        assert!(check_program(src).is_empty());
    }

    #[test]
    fn detects_context_side_effect_e402() {
        let src = r#"
            rule BadContext() {
                context {
                    res_before = db.StockReservation.get_or_init(order_id, sku_id);
                }
                impl @ai {}
            }
        "#;
        let diags = check_program(src);
        assert!(diags.iter().any(|d| d.code == "E402_CONTEXT_SIDE_EFFECT"));
    }

    #[test]
    fn detects_idempotency_order_and_missing_key_e403() {
        let src = r#"
            rule BadIdempOrder() {
                context {
                    sku_before = db.Sku.get(sku_id);
                }
                idempotency {
                    replay: return_previous_result;
                }
                impl @ai {}
            }
        "#;
        let diags = check_program(src);
        let e403_count = diags
            .iter()
            .filter(|d| d.code == "E403_IDEMPOTENCY_ORDER")
            .count();
        assert_eq!(e403_count, 2);
    }

    #[test]
    fn detects_missing_after_write_effect_e405_and_unpreserved_err_e401() {
        let src = r#"
            rule BadContract() {
                contract {
                    ensures(result.is_ok() implies wallet_after.balance == 100);
                    ensures(result.is_err() implies wallet_after.balance == 0);
                }
                effects {
                    write(db.Account, by: account_id);
                }
                impl @ai {}
            }
        "#;
        let diags = check_program(src);
        assert!(diags.iter().any(|d| d.code == "E405_AFTER_SNAPSHOT_MISSING"));
        assert!(diags.iter().any(|d| d.code == "E401_CONTRACT_UNVERIFIABLE"));
    }
}


```