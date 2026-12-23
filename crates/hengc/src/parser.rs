//! 语法分析器：把 token 序列解析成 `ProgramAst`。
//!
//! 设计约束：**永不 panic**。遇到无法解析的内容时跳过该片段继续，产出尽可能完整的 AST。

use crate::ast::*;
use crate::expr::{Arg, BinOp, Block, Expr, MatchArm, MatchBody, OrHandler, Pattern, Stmt, UnOp};
use crate::lexer::{Token, TokenKind};

/// 块嵌套上限：病态输入（如数千层 `{}`）必须在可控深度内停止解析，
/// 否则递归下降会栈溢出——「永不 panic」也包含不因栈耗尽而 abort。
const MAX_BLOCK_DEPTH: usize = 64;

pub struct Parser {
    tokens: Vec<Token>,
    idx: usize,
    block_depth: usize,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            idx: 0,
            block_depth: 0,
        }
    }

    pub fn parse_program(&mut self) -> ProgramAst {
        let mut ast = ProgramAst::default();
        loop {
            match self.peek().kind {
                TokenKind::Eof => break,
                TokenKind::Ident(ref name) => {
                    let name = name.clone();
                    match name.as_str() {
                        "import" => {
                            let line = self.peek().line;
                            self.bump();
                            if let Some((module, _)) = self.expect_ident() {
                                // 可选 `as <别名>`。
                                let mut alias = None;
                                if self.at_ident("as") {
                                    self.bump();
                                    if let Some((a, _)) = self.expect_ident() {
                                        alias = Some(a);
                                    }
                                }
                                if matches!(self.peek().kind, TokenKind::Semi) {
                                    self.bump();
                                }
                                ast.imports.push(crate::ast::ImportDecl {
                                    name: module,
                                    alias,
                                    line,
                                });
                            }
                        }
                        "pub" => {
                            self.bump();
                            let kw = match self.peek().kind {
                                TokenKind::Ident(ref k) => k.clone(),
                                _ => {
                                    self.skip_to_recovery_point();
                                    continue;
                                }
                            };
                            if !self.parse_named_decl(&mut ast, &kw, true) {
                                self.skip_to_recovery_point();
                            }
                        }
                        "service" => {
                            if let Some(s) = self.parse_service_decl() {
                                ast.services.push(s);
                            }
                        }
                        other => {
                            if !self.parse_named_decl(&mut ast, other, false) {
                                self.skip_to_recovery_point();
                            }
                        }
                    }
                }
                _ => {
                    self.bump();
                }
            }
        }
        ast
    }

    // ---------- token 游标辅助 ----------

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.idx)
            .unwrap_or_else(|| self.eof_token())
    }

    fn peek_at(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.idx + offset)
            .unwrap_or_else(|| self.eof_token())
    }

    fn eof_token(&self) -> &Token {
        static EOF: std::sync::OnceLock<Token> = std::sync::OnceLock::new();
        EOF.get_or_init(|| Token {
            kind: TokenKind::Eof,
            line: 1,
        })
    }

    fn bump(&mut self) -> Token {
        let t = self.peek().clone();
        if self.idx < self.tokens.len() {
            self.idx += 1;
        }
        t
    }

    fn at_ident(&self, name: &str) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(s) if s == name)
    }

    fn expect_ident(&mut self) -> Option<(String, usize)> {
        match self.peek().kind {
            TokenKind::Ident(ref s) => {
                let line = self.peek().line;
                let s = s.clone();
                self.bump();
                Some((s, line))
            }
            _ => None,
        }
    }

    /// 跳到下一个可恢复点：语句结束 `;` 或块结束 `}`。
    fn skip_to_recovery_point(&mut self) {
        let mut depth = 0i32;
        loop {
            match self.peek().kind {
                TokenKind::Eof => return,
                TokenKind::LBrace => {
                    depth += 1;
                    self.bump();
                }
                TokenKind::RBrace => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                    self.bump();
                }
                TokenKind::Semi if depth == 0 => {
                    self.bump();
                    return;
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// 若当前位置是 `(`，收集到配对的 `)` 为止的所有 token（不含这对括号）。
    fn collect_paren_block(&mut self) -> Option<Vec<Token>> {
        if !matches!(self.peek().kind, TokenKind::LParen) {
            return None;
        }
        self.bump();
        let mut out = Vec::new();
        let mut depth = 0i32;
        loop {
            match self.peek().kind {
                TokenKind::Eof => break,
                TokenKind::LParen => {
                    depth += 1;
                    out.push(self.bump());
                }
                TokenKind::RParen => {
                    if depth == 0 {
                        self.bump();
                        break;
                    }
                    depth -= 1;
                    out.push(self.bump());
                }
                _ => out.push(self.bump()),
            }
        }
        Some(out)
    }

    /// 若当前位置是 `{`，收集到配对的 `}` 为止的所有 token（不含这对大括号）。
    /// 返回 `None` 表示当前位置不是 `{`。
    fn collect_brace_block(&mut self) -> Option<Vec<Token>> {
        if !matches!(self.peek().kind, TokenKind::LBrace) {
            return None;
        }
        self.bump();
        let mut out = Vec::new();
        let mut depth = 0i32;
        loop {
            match self.peek().kind {
                TokenKind::Eof => break,
                TokenKind::LBrace => {
                    depth += 1;
                    out.push(self.bump());
                }
                TokenKind::RBrace => {
                    if depth == 0 {
                        self.bump();
                        break;
                    }
                    depth -= 1;
                    out.push(self.bump());
                }
                _ => out.push(self.bump()),
            }
        }
        Some(out)
    }

    // ---------- 声明解析 ----------

    /// 解析一个具名顶层声明（`type` / `schema` / `enum` / `state` / `rule` / `function`）。
    ///
    /// `kw` 是关键字（当前 token），`is_pub` 表示是否带 `pub` 前缀。
    /// 返回 `false` 表示关键字不认识（调用方做恢复）。
    fn parse_named_decl(&mut self, ast: &mut ProgramAst, kw: &str, is_pub: bool) -> bool {
        match kw {
            "type" => {
                if let Some(mut t) = self.parse_type_decl() {
                    t.is_pub = is_pub;
                    ast.types.push(t);
                }
            }
            "schema" => {
                let mut schemas = self.parse_schema_decl();
                for s in &mut schemas {
                    s.is_pub = is_pub;
                }
                ast.schemas.extend(schemas);
            }
            "enum" => {
                if let Some(mut e) = self.parse_enum_decl() {
                    e.is_pub = is_pub;
                    ast.enums.push(e);
                }
            }
            "state" => {
                if let Some(mut s) = self.parse_state_decl() {
                    s.is_pub = is_pub;
                    ast.states.push(s);
                }
            }
            "rule" => {
                if let Some(mut r) = self.parse_rule_decl() {
                    r.is_pub = is_pub;
                    ast.rules.push(r);
                }
            }
            "function" => {
                if let Some(mut f) = self.parse_function_decl() {
                    f.is_pub = is_pub;
                    ast.functions.push(f);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn parse_type_decl(&mut self) -> Option<TypeDecl> {
        let line = self.peek().line;
        self.bump(); // `type`
        let (name, _) = self.expect_ident()?;
        if !matches!(self.peek().kind, TokenKind::Equals) {
            self.skip_to_recovery_point();
            return None;
        }
        self.bump(); // `=`
        let kind = self.parse_type_kind()?;
        // 允许尾随分号。
        if matches!(self.peek().kind, TokenKind::Semi) {
            self.bump();
        }
        Some(TypeDecl {
            name,
            kind,
            line,
            is_pub: false,
        })
    }

    fn parse_type_kind(&mut self) -> Option<TypeKind> {
        // 支持限定名：`Id<m.Sku>`、`type X = m.Qty;`。
        let base = self.read_qualified_ident()?;
        match base.as_str() {
            "Int" => {
                let args = self.parse_named_args();
                Some(TypeKind::Int {
                    min: args.get("min").and_then(|v| v.parse::<i64>().ok()),
                    max: args.get("max").and_then(|v| v.parse::<i64>().ok()),
                })
            }
            "Decimal" => {
                let args = self.parse_named_args();
                Some(TypeKind::Decimal {
                    currency: args.get("cur").cloned().unwrap_or_default(),
                    scale: args
                        .get("scale")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(2),
                    min: args.get("min").and_then(|v| v.parse::<i64>().ok()),
                    max: args.get("max").and_then(|v| v.parse::<i64>().ok()),
                })
            }
            "Id" => {
                // `Id<Entity>`
                if matches!(self.peek().kind, TokenKind::Lt) {
                    self.bump();
                }
                let entity = self.read_qualified_ident()?;
                if matches!(self.peek().kind, TokenKind::Gt) {
                    self.bump();
                }
                Some(TypeKind::Id { entity })
            }
            other => Some(TypeKind::Alias {
                target: other.to_string(),
            }),
        }
    }

    /// 解析 `(name: value, ...)` 形式的具名参数。
    fn parse_named_args(&mut self) -> std::collections::HashMap<String, String> {
        let mut out = std::collections::HashMap::new();
        if !matches!(self.peek().kind, TokenKind::LParen) {
            return out;
        }
        self.bump();
        loop {
            match self.peek().kind {
                TokenKind::RParen => {
                    self.bump();
                    break;
                }
                TokenKind::Eof => break,
                TokenKind::Comma => {
                    self.bump();
                }
                _ => {
                    let key = match self.expect_ident() {
                        Some((k, _)) => k,
                        None => {
                            self.bump();
                            continue;
                        }
                    };
                    let mut value = String::new();
                    if matches!(self.peek().kind, TokenKind::Colon) {
                        self.bump();
                        value = self.read_value_text();
                    }
                    out.insert(key, value);
                }
            }
        }
        out
    }

    /// 读取一个值（数字字面量或标识符），返回其文本。
    fn read_value_text(&mut self) -> String {
        match self.peek().kind {
            TokenKind::NumberLit(ref s) => {
                let s = s.clone();
                self.bump();
                s
            }
            TokenKind::Ident(ref s) => {
                let s = s.clone();
                self.bump();
                s
            }
            TokenKind::StringLit(ref s) => {
                let s = s.clone();
                self.bump();
                s
            }
            _ => String::new(),
        }
    }

    /// 解析 `schema { Entity { field: Type; ... } ... }`，返回全部实体声明。
    pub fn parse_schema_decl(&mut self) -> Vec<SchemaDecl> {
        self.bump(); // `schema`
        let body = match self.collect_brace_block() {
            Some(b) => b,
            None => return Vec::new(),
        };
        let mut schemas = Vec::new();
        let mut sub = Parser::new(body);
        while !matches!(sub.peek().kind, TokenKind::Eof) {
            let (entity, ent_line) = match sub.expect_ident() {
                Some(v) => v,
                None => {
                    sub.bump();
                    continue;
                }
            };
            let fields_body = match sub.collect_brace_block() {
                Some(b) => b,
                None => {
                    // 无字段体，跳过本实体。
                    continue;
                }
            };
            let mut fields = Vec::new();
            let mut fsub = Parser::new(fields_body);
            while !matches!(fsub.peek().kind, TokenKind::Eof) {
                let (fname, fline) = match fsub.expect_ident() {
                    Some(v) => v,
                    None => {
                        fsub.bump();
                        continue;
                    }
                };
                let mut ty = String::new();
                if matches!(fsub.peek().kind, TokenKind::Colon) {
                    fsub.bump();
                    ty = fsub.read_type_text();
                }
                if matches!(fsub.peek().kind, TokenKind::Semi) {
                    fsub.bump();
                }
                fields.push(SchemaField {
                    name: fname,
                    ty,
                    line: fline,
                });
            }
            schemas.push(SchemaDecl {
                is_pub: false,
                entity,
                fields,
                line: ent_line,
            });
        }
        schemas
    }

    /// 解析 `enum Name { Variant; ... }`。
    pub fn parse_enum_decl(&mut self) -> Option<EnumDecl> {
        let line = self.peek().line;
        self.bump(); // `enum`
        let (name, _) = self.expect_ident()?;
        let body = self.collect_brace_block()?;
        let mut variants = Vec::new();
        let mut sub = Parser::new(body);
        while !matches!(sub.peek().kind, TokenKind::Eof) {
            match sub.expect_ident() {
                Some((v, _)) => variants.push(v),
                None => {
                    sub.bump();
                    continue;
                }
            }
            if matches!(sub.peek().kind, TokenKind::Semi) {
                sub.bump();
            }
        }
        Some(EnumDecl {
            name,
            variants,
            line,
            is_pub: false,
        })
    }

    pub fn parse_state_decl(&mut self) -> Option<StateDecl> {
        let line = self.peek().line;
        self.bump(); // `state`
        let (name, _) = self.expect_ident()?;
        let body = self.collect_brace_block()?;
        let mut variants = Vec::new();
        let mut transitions = Vec::new();
        let mut sub = Parser::new(body);
        while !matches!(sub.peek().kind, TokenKind::Eof) {
            if sub.at_ident("transitions") {
                sub.bump();
                if let Some(tbody) = sub.collect_brace_block() {
                    let mut tsub = Parser::new(tbody);
                    while !matches!(tsub.peek().kind, TokenKind::Eof) {
                        let from = match tsub.expect_ident() {
                            Some((f, _)) => f,
                            None => {
                                tsub.bump();
                                continue;
                            }
                        };
                        if matches!(tsub.peek().kind, TokenKind::Arrow) {
                            tsub.bump();
                        }
                        let (to, tline) = match tsub.expect_ident() {
                            Some((t, l)) => (t, l),
                            None => {
                                tsub.bump();
                                continue;
                            }
                        };
                        if matches!(tsub.peek().kind, TokenKind::Semi) {
                            tsub.bump();
                        }
                        transitions.push(TransitionEdge {
                            from,
                            to,
                            line: tline,
                        });
                    }
                }
                continue;
            }
            let (variant, _) = match sub.expect_ident() {
                Some(v) => v,
                None => {
                    sub.bump();
                    continue;
                }
            };
            if matches!(sub.peek().kind, TokenKind::Semi) {
                sub.bump();
            }
            variants.push(variant);
        }
        Some(StateDecl {
            name,
            variants,
            transitions,
            line,
            is_pub: false,
        })
    }

    // ---------- service 解析 ----------

    /// `service <名字> { route ... }`：把 rule 声明成 HTTP 路由。
    pub fn parse_service_decl(&mut self) -> Option<ServiceDecl> {
        let line = self.peek().line;
        self.bump(); // `service`
        let (name, _) = self.expect_ident()?;
        let body = self.collect_brace_block()?;
        let mut routes = Vec::new();
        let mut sub = Parser::new(body);
        while !matches!(sub.peek().kind, TokenKind::Eof) {
            if sub.at_ident("route") {
                match sub.parse_route_decl() {
                    Some(r) => routes.push(r),
                    None => sub.skip_to_recovery_point(),
                }
                continue;
            }
            sub.bump();
        }
        Some(ServiceDecl { name, routes, line })
    }

    /// `route <METHOD> <path> [-> <Rule>] [as <名字>] [ { ... } ]`
    fn parse_route_decl(&mut self) -> Option<RouteDecl> {
        let line = self.peek().line;
        self.bump(); // `route`
        let (method, _) = self.expect_ident()?;
        let path = self.collect_path()?;
        let mut rule = String::new();
        let mut response = None;
        if matches!(self.peek().kind, TokenKind::Arrow) {
            self.bump();
            rule = self.read_qualified_ident()?;
        }
        if self.at_ident("as") {
            self.bump();
            let (r, _) = self.expect_ident()?;
            response = Some(r);
        }
        let mut bindings = Vec::new();
        let mut errors = Vec::new();
        if matches!(self.peek().kind, TokenKind::LBrace) {
            if let Some(body) = self.collect_brace_block() {
                let mut sub = Parser::new(body);
                while !matches!(sub.peek().kind, TokenKind::Eof) {
                    let source = if sub.at_ident("path") {
                        Some(BindingSource::Path)
                    } else if sub.at_ident("query") {
                        Some(BindingSource::Query)
                    } else if sub.at_ident("body") {
                        Some(BindingSource::Body)
                    } else {
                        None
                    };
                    if let Some(source) = source {
                        let bline = sub.peek().line;
                        sub.bump();
                        let (name, _) = match sub.expect_ident() {
                            Some(v) => v,
                            None => {
                                sub.bump();
                                continue;
                            }
                        };
                        if matches!(sub.peek().kind, TokenKind::Colon) {
                            sub.bump();
                        }
                        let ty = match sub.parse_type_ref() {
                            Some(t) => t,
                            None => continue,
                        };
                        if matches!(sub.peek().kind, TokenKind::Semi) {
                            sub.bump();
                        }
                        bindings.push(ParamBindingDecl {
                            source,
                            name,
                            ty,
                            line: bline,
                        });
                        continue;
                    }
                    if sub.at_ident("error") {
                        let eline = sub.peek().line;
                        sub.bump();
                        let (variant, _) = match sub.expect_ident() {
                            Some(v) => v,
                            None => {
                                sub.bump();
                                continue;
                            }
                        };
                        if matches!(sub.peek().kind, TokenKind::Arrow) {
                            sub.bump();
                        }
                        let status = match sub.peek().kind {
                            TokenKind::NumberLit(ref n) => {
                                let raw = n.clone();
                                sub.bump();
                                raw.parse::<u16>().unwrap_or(0)
                            }
                            _ => {
                                sub.bump();
                                continue;
                            }
                        };
                        if matches!(sub.peek().kind, TokenKind::Semi) {
                            sub.bump();
                        }
                        errors.push(ErrorMappingDecl {
                            variant,
                            status,
                            line: eline,
                        });
                        continue;
                    }
                    sub.bump();
                }
            }
        }
        if matches!(self.peek().kind, TokenKind::Semi) {
            self.bump();
        }
        Some(RouteDecl {
            method,
            path,
            rule,
            response,
            bindings,
            errors,
            line,
        })
    }

    /// 收集路径模板：`/orders/{order_id}` → `/orders/{order_id}`。
    ///
    /// 词法上路径由 `/`、标识符与 `{标识符}` 拼成，因此这里逐 token 拼接。
    fn collect_path(&mut self) -> Option<String> {
        let mut out = String::new();
        loop {
            match self.peek().kind {
                TokenKind::Slash => {
                    self.bump();
                    out.push('/');
                }
                TokenKind::Ident(ref s) => {
                    let s = s.clone();
                    self.bump();
                    out.push_str(&s);
                }
                TokenKind::LBrace => {
                    self.bump();
                    let (name, _) = self.expect_ident()?;
                    if !matches!(self.peek().kind, TokenKind::RBrace) {
                        return None;
                    }
                    self.bump();
                    out.push('{');
                    out.push_str(&name);
                    out.push('}');
                }
                _ => break,
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    /// 收集类型引用：`Int`、`Id<Order>`、`Option<Int>`。
    fn parse_type_ref(&mut self) -> Option<String> {
        let mut out = self.read_qualified_ident()?;
        if matches!(self.peek().kind, TokenKind::Lt) {
            self.bump();
            out.push('<');
            let mut depth = 1usize;
            while depth > 0 {
                match self.peek().kind {
                    TokenKind::Eof => return None,
                    TokenKind::Lt => {
                        depth += 1;
                        self.bump();
                        out.push('<');
                    }
                    TokenKind::Gt => {
                        depth -= 1;
                        self.bump();
                        out.push('>');
                    }
                    TokenKind::Ident(_) => {
                        if let Some(seg) = self.read_qualified_ident() {
                            out.push_str(&seg);
                        }
                    }
                    TokenKind::Comma => {
                        self.bump();
                        out.push(',');
                    }
                    _ => {
                        self.bump();
                    }
                }
            }
        }
        Some(out)
    }

    // ---------- rule 解析 ----------

    pub fn parse_rule_decl(&mut self) -> Option<RuleDecl> {
        let line = self.peek().line;
        self.bump(); // `rule`
        let (name, _) = self.expect_ident()?;
        self.parse_rule_like(line, name)
    }

    /// `function <名字>(...) [: <返回类型>] { ... }`：纯计算单元。
    ///
    /// 块结构与 rule 同构（`intent` / `contract` / `impl` 可用；`effects` /
    /// `context` / `idempotency` 解析出来只为了在检查期报 E703）。
    pub fn parse_function_decl(&mut self) -> Option<FunctionDecl> {
        let line = self.peek().line;
        self.bump(); // `function`
        let (name, _) = self.expect_ident()?;
        // 可选类型参数列表：`<T: Numeric, U>`。
        let type_params = self.parse_type_params();
        let rule = self.parse_rule_like(line, name)?;
        Some(FunctionDecl {
            is_pub: false,
            name: rule.name,
            line: rule.line,
            params: rule.params,
            return_type: rule.return_type,
            intent: rule.intent,
            has_effects: !rule.effects.is_empty(),
            has_context: !rule.context_bindings.is_empty(),
            has_idempotency: rule.idempotency.is_some(),
            contract: rule.contract,
            impl_body: rule.impl_body,
            type_params,
        })
    }

    /// 解析类型参数列表：`<T: Numeric, U>`（没有 `<` 时返回空）。
    fn parse_type_params(&mut self) -> Vec<TypeParamDecl> {
        let mut out = Vec::new();
        if !matches!(self.peek().kind, TokenKind::Lt) {
            return out;
        }
        self.bump(); // `<`
        loop {
            match self.peek().kind {
                TokenKind::Gt => {
                    self.bump();
                    break;
                }
                TokenKind::Eof => break,
                TokenKind::Comma => {
                    self.bump();
                }
                TokenKind::Ident(_) => {
                    let line = self.peek().line;
                    let Some((name, _)) = self.expect_ident() else {
                        break;
                    };
                    let mut constraint = None;
                    if matches!(self.peek().kind, TokenKind::Colon) {
                        self.bump();
                        if let Some((c, _)) = self.expect_ident() {
                            constraint = Some(c);
                        }
                    }
                    out.push(TypeParamDecl {
                        name,
                        constraint,
                        line,
                    });
                }
                _ => break,
            }
        }
        out
    }

    /// `rule` 与 `function` 共用的声明体解析（关键字与名字已消费；`line` 为关键字所在行）。
    fn parse_rule_like(&mut self, line: usize, name: String) -> Option<RuleDecl> {
        let params = self.parse_rule_params();
        let mut return_type = None;
        if matches!(self.peek().kind, TokenKind::Colon) {
            self.bump();
            return_type = Some(self.read_type_text());
        }
        let body = self.collect_brace_block()?;

        let mut rule = RuleDecl {
            is_pub: false,
            name,
            line,
            impl_body: Vec::new(),
            params,
            return_type,
            intent: None,
            idempotency: None,
            context_bindings: Vec::new(),
            contract: None,
            effects: Vec::new(),
        };

        let mut sub = Parser::new(body);
        let mut seen_context = false;
        while !matches!(sub.peek().kind, TokenKind::Eof) {
            match &sub.peek().kind {
                TokenKind::Ident(kw) => {
                    let kw = kw.clone();
                    match kw.as_str() {
                        "intent" => {
                            sub.bump();
                            if let Some(b) = sub.collect_brace_block() {
                                let mut text = String::new();
                                for t in &b {
                                    if let TokenKind::StringLit(s) = &t.kind {
                                        if !text.is_empty() {
                                            text.push(' ');
                                        }
                                        text.push_str(s);
                                    }
                                }
                                rule.intent = Some(text);
                            }
                        }
                        "idempotency" => {
                            sub.bump();
                            let decl_line = sub.peek().line;
                            if let Some(b) = sub.collect_brace_block() {
                                let d = parse_idempotency_block(&b, decl_line, seen_context);
                                rule.idempotency = Some(d);
                            }
                        }
                        "context" => {
                            sub.bump();
                            seen_context = true;
                            if let Some(b) = sub.collect_brace_block() {
                                rule.context_bindings = parse_context_bindings(&b);
                            }
                        }
                        "contract" => {
                            sub.bump();
                            if let Some(b) = sub.collect_brace_block() {
                                rule.contract = Some(parse_contract_block(&b));
                            }
                        }
                        "effects" => {
                            sub.bump();
                            if let Some(b) = sub.collect_brace_block() {
                                rule.effects = parse_effects_block(&b);
                            }
                        }
                        "impl" => {
                            sub.bump();
                            // 可选的 `@ai` 标记。
                            if matches!(sub.peek().kind, TokenKind::At) {
                                sub.bump();
                                // `@ai` 中的标记名
                                if matches!(sub.peek().kind, TokenKind::Ident(_)) {
                                    sub.bump();
                                }
                            }
                            if let Some(b) = sub.collect_brace_block() {
                                rule.impl_body = sub.parse_stmt_list(b);
                            }
                        }
                        _ => {
                            sub.bump();
                        }
                    }
                }
                _ => {
                    sub.bump();
                }
            }
        }
        Some(rule)
    }

    fn parse_rule_params(&mut self) -> Vec<Param> {
        let mut out = Vec::new();
        if !matches!(self.peek().kind, TokenKind::LParen) {
            return out;
        }
        self.bump();
        loop {
            match self.peek().kind {
                TokenKind::RParen => {
                    self.bump();
                    break;
                }
                TokenKind::Eof => break,
                TokenKind::Comma => {
                    self.bump();
                }
                _ => {
                    let param_line = self.peek().line;
                    let (pname, _) = match self.expect_ident() {
                        Some(v) => v,
                        None => {
                            self.bump();
                            continue;
                        }
                    };
                    let mut ty = String::new();
                    if matches!(self.peek().kind, TokenKind::Colon) {
                        self.bump();
                        ty = self.read_type_text();
                    }
                    let mut default = None;
                    if matches!(self.peek().kind, TokenKind::Equals) {
                        self.bump();
                        if let TokenKind::NumberLit(ref s) = self.peek().kind {
                            default = s.parse::<i64>().ok();
                            self.bump();
                        }
                    }
                    out.push(Param {
                        name: pname,
                        ty,
                        default,
                        line: param_line,
                    });
                }
            }
        }
        out
    }

    // ---------- 表达式与语句解析 ----------

    /// 解析一个表达式（最低优先级）。
    pub fn parse_expr(&mut self) -> Option<Expr> {
        self.parse_expr_prec(1)
    }

    /// 按优先级爬升解析表达式。
    fn parse_expr_prec(&mut self, min_prec: u8) -> Option<Expr> {
        let mut lhs = self.parse_unary()?;
        while let Some((op, prec)) = self.peek_binop() {
            if prec < min_prec {
                break;
            }
            self.bump();
            let rhs = self.parse_expr_prec(prec + 1)?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        // 区间 `a..b`：优先级低于算术、高于 `or`。
        if min_prec <= 1 && matches!(self.peek().kind, TokenKind::DotDot) {
            self.bump();
            let end = self.parse_expr_prec(2)?;
            lhs = Expr::Range {
                start: Box::new(lhs),
                end: Box::new(end),
            };
        }
        // `or` 处理：最低优先级，出现在表达式层，因此 `let x = e or {...}`
        // 与 `e or raise E;` 都能正确挂接。
        if min_prec <= 1 && self.at_ident("or") {
            self.bump();
            let handler = if self.at_ident("raise") {
                self.bump();
                let error = self.parse_expr()?;
                OrHandler::Raise {
                    error: Box::new(error),
                }
            } else {
                let b = self.parse_block()?;
                OrHandler::Block(b)
            };
            lhs = Expr::Or {
                expr: Box::new(lhs),
                handler,
            };
        }
        Some(lhs)
    }

    /// 查看当前位置是否为二元运算符。
    fn peek_binop(&self) -> Option<(BinOp, u8)> {
        match &self.peek().kind {
            TokenKind::OrOr => Some((BinOp::Or, 1)),
            TokenKind::AndAnd => Some((BinOp::And, 2)),
            TokenKind::EqEq => Some((BinOp::Eq, 3)),
            TokenKind::Ne => Some((BinOp::Ne, 3)),
            TokenKind::Lt => Some((BinOp::Lt, 4)),
            TokenKind::Le => Some((BinOp::Le, 4)),
            TokenKind::Gt => Some((BinOp::Gt, 4)),
            TokenKind::Ge => Some((BinOp::Ge, 4)),
            TokenKind::Plus => Some((BinOp::Add, 5)),
            TokenKind::Minus => Some((BinOp::Sub, 5)),
            TokenKind::Star => Some((BinOp::Mul, 6)),
            TokenKind::Slash => Some((BinOp::Div, 6)),
            TokenKind::Percent => Some((BinOp::Rem, 6)),
            _ => None,
        }
    }

    /// 解析一元表达式与后缀（调用、字段访问）。
    fn parse_unary(&mut self) -> Option<Expr> {
        let mut expr = match &self.peek().kind {
            TokenKind::Minus => {
                self.bump();
                let operand = self.parse_unary()?;
                Expr::Unary {
                    op: UnOp::Neg,
                    operand: Box::new(operand),
                }
            }
            TokenKind::Bang => {
                self.bump();
                let operand = self.parse_unary()?;
                Expr::Unary {
                    op: UnOp::Not,
                    operand: Box::new(operand),
                }
            }
            _ => self.parse_primary()?,
        };
        // 后缀循环
        loop {
            match self.peek().kind {
                TokenKind::Dot => {
                    self.bump();
                    let (name, _) = self.expect_ident()?;
                    if matches!(self.peek().kind, TokenKind::LParen) {
                        let args = self.parse_call_args()?;
                        expr = Expr::MethodCall {
                            receiver: Box::new(expr),
                            method: name,
                            args,
                        };
                    } else {
                        expr = Expr::Field {
                            base: Box::new(expr),
                            name,
                        };
                    }
                }
                TokenKind::LParen => {
                    let args = self.parse_call_args()?;
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                    };
                }
                _ => break,
            }
        }
        Some(expr)
    }

    /// 解析调用实参列表（不含外层括号）。
    fn parse_call_args(&mut self) -> Option<Vec<Arg>> {
        self.bump(); // `(`
        let mut args = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::RParen => {
                    self.bump();
                    break;
                }
                TokenKind::Eof => break,
                TokenKind::Comma => {
                    self.bump();
                }
                _ => {
                    // 具名实参：`name: value`
                    if matches!(&self.peek().kind, TokenKind::Ident(_))
                        && matches!(self.peek_at(1).kind, TokenKind::Colon)
                    {
                        let (name, _) = self.expect_ident()?;
                        self.bump(); // `:`
                        let value = self.parse_expr()?;
                        args.push(Arg::Named { name, value });
                    } else {
                        let value = self.parse_expr()?;
                        args.push(Arg::Positional(value));
                    }
                }
            }
        }
        Some(args)
    }

    /// 解析基本表达式（字面量、标识符、路径、括号、match、if、块）。
    fn parse_primary(&mut self) -> Option<Expr> {
        match self.peek().kind {
            TokenKind::NumberLit(ref s) => {
                let s = s.clone();
                self.bump();
                Some(Expr::IntLiteral(s.parse::<i64>().ok()?))
            }
            TokenKind::StringLit(ref s) => {
                let s = s.clone();
                self.bump();
                Some(Expr::StringLiteral(s))
            }
            TokenKind::LParen => {
                self.bump();
                let e = self.parse_expr()?;
                if matches!(self.peek().kind, TokenKind::RParen) {
                    self.bump();
                }
                Some(e)
            }
            TokenKind::LBrace => {
                let block = self.parse_block()?;
                Some(Expr::Block { stmts: block.stmts })
            }
            TokenKind::Ident(ref name) => {
                let name = name.clone();
                match name.as_str() {
                    "true" => {
                        self.bump();
                        return Some(Expr::BoolLiteral(true));
                    }
                    "false" => {
                        self.bump();
                        return Some(Expr::BoolLiteral(false));
                    }
                    "match" => return self.parse_match_expr(),
                    "if" => return self.parse_if_expr(),
                    _ => {}
                }
                self.bump();
                // 路径 vs 字段访问：按大小写约定区分。
                // - 大写开头（类型/枚举变体/构造器）：`ReservationStatus.Reserved` 是路径；
                // - 小写开头（局部变量）：`sku.available_qty` 是字段访问。
                let is_path_root = name
                    .chars()
                    .next()
                    .map(|c| c.is_uppercase())
                    .unwrap_or(false);
                if is_path_root
                    && matches!(self.peek().kind, TokenKind::Dot)
                    && matches!(self.peek_at(1).kind, TokenKind::Ident(_))
                {
                    let mut segments = vec![name.clone()];
                    while matches!(self.peek().kind, TokenKind::Dot)
                        && matches!(self.peek_at(1).kind, TokenKind::Ident(_))
                        && !matches!(self.peek_at(2).kind, TokenKind::LParen)
                    {
                        self.bump();
                        let (seg, _) = self.expect_ident()?;
                        segments.push(seg);
                    }
                    return Some(Expr::Path { segments });
                }
                if is_path_root {
                    return Some(Expr::Path {
                        segments: vec![name.clone()],
                    });
                }
                Some(Expr::Ident(name))
            }
            _ => None,
        }
    }

    /// 解析 `match (scrutinee) { pattern => body, ... }`。
    fn parse_match_expr(&mut self) -> Option<Expr> {
        self.bump(); // `match`
        let scrutinee = self.parse_expr()?;
        let body = self.collect_brace_block()?;
        let mut arms = Vec::new();
        let mut sub = Parser::new(body);
        while !matches!(sub.peek().kind, TokenKind::Eof) {
            let pattern = sub.parse_pattern()?;
            if matches!(sub.peek().kind, TokenKind::FatArrow) {
                sub.bump();
            }
            // 分支体既可能是表达式（`Some(s) => s`），也可能是语句（`None => return Err(...)`）。
            let arm_body = match sub.parse_stmt()? {
                Stmt::Expr { expr, .. } => MatchBody::Expr(expr),
                other => MatchBody::Stmt(other),
            };
            arms.push(MatchArm {
                pattern,
                body: arm_body,
            });
            if matches!(sub.peek().kind, TokenKind::Comma) {
                sub.bump();
            }
        }
        Some(Expr::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        })
    }

    /// 解析模式。
    fn parse_pattern(&mut self) -> Option<Pattern> {
        match &self.peek().kind {
            TokenKind::Ident(ref s) if s == "_" => {
                self.bump();
                Some(Pattern::Wildcard)
            }
            TokenKind::Ident(ref s) => {
                let name = s.clone();
                self.bump();
                if matches!(self.peek().kind, TokenKind::LParen) {
                    self.bump();
                    let mut binding = None;
                    if matches!(&self.peek().kind, TokenKind::Ident(ref s) if s != "None") {
                        let (b, _) = self.expect_ident()?;
                        binding = Some(b);
                    }
                    if matches!(self.peek().kind, TokenKind::RParen) {
                        self.bump();
                    }
                    Some(Pattern::Variant {
                        path: vec![name],
                        binding,
                    })
                } else if name == "None" {
                    Some(Pattern::Variant {
                        path: vec![name],
                        binding: None,
                    })
                } else {
                    Some(Pattern::Binding(name))
                }
            }
            TokenKind::NumberLit(ref s) => {
                let s = s.clone();
                self.bump();
                Some(Pattern::IntLiteral(s.parse::<i64>().ok()?))
            }
            _ => None,
        }
    }

    /// 解析 `if cond { .. } else { .. }` 表达式。
    fn parse_if_expr(&mut self) -> Option<Expr> {
        self.bump(); // `if`
        let cond = self.parse_expr()?;
        let then_branch = self.parse_block()?;
        let mut else_branch = None;
        if self.at_ident("else") {
            self.bump();
            let b = self.parse_block()?;
            else_branch = Some(Box::new(Expr::Block { stmts: b.stmts }));
        }
        Some(Expr::If {
            cond: Box::new(cond),
            then_branch: Box::new(Expr::Block {
                stmts: then_branch.stmts,
            }),
            else_branch,
        })
    }

    // ---------- 语句解析 ----------

    /// 解析 `{ ... }` 语句块。
    pub fn parse_block(&mut self) -> Option<Block> {
        if self.block_depth >= MAX_BLOCK_DEPTH {
            // 超过上限：放弃该块，上层会跳过一个 token 继续，避免无限递归。
            return None;
        }
        let tokens = self.collect_brace_block()?;
        let saved = self.block_depth;
        self.block_depth += 1;
        let stmts = self.parse_stmt_list(tokens);
        self.block_depth = saved;
        Some(Block { stmts })
    }

    /// 解析一串 token 为语句序列。
    pub fn parse_stmt_list(&mut self, tokens: Vec<Token>) -> Vec<Stmt> {
        let mut sub = Parser::new(tokens);
        // 继承嵌套深度：`parse_stmt_list` 会新建 Parser，不继承就绕过了上限。
        sub.block_depth = self.block_depth;
        let mut out = Vec::new();
        while !matches!(sub.peek().kind, TokenKind::Eof) {
            match sub.parse_stmt() {
                Some(s) => out.push(s),
                None => {
                    // 无法解析：跳过一个 token，避免死循环。
                    sub.bump();
                }
            }
        }
        out
    }

    /// 解析一条语句。
    pub fn parse_stmt(&mut self) -> Option<Stmt> {
        let line = self.peek().line;
        match &self.peek().kind {
            TokenKind::Ident(kw) => {
                let kw = kw.clone();
                match kw.as_str() {
                    "let" => {
                        self.bump();
                        // 可选的 `mut`：Heng 的局部绑定本身可变，这里接受并忽略 `mut`。
                        if self.at_ident("mut") {
                            self.bump();
                        }
                        let (name, _) = self.expect_ident()?;
                        let mut ty = None;
                        if matches!(self.peek().kind, TokenKind::Colon) {
                            self.bump();
                            ty = Some(self.read_type_text());
                        }
                        if matches!(self.peek().kind, TokenKind::Equals) {
                            self.bump();
                        }
                        let init = self.parse_expr()?;
                        if matches!(self.peek().kind, TokenKind::Semi) {
                            self.bump();
                        }
                        Some(Stmt::Let {
                            name,
                            ty,
                            init,
                            line,
                        })
                    }
                    "return" => {
                        self.bump();
                        let mut value = None;
                        if !matches!(
                            self.peek().kind,
                            TokenKind::Semi | TokenKind::RBrace | TokenKind::Eof
                        ) {
                            value = Some(self.parse_expr()?);
                        }
                        if matches!(self.peek().kind, TokenKind::Semi) {
                            self.bump();
                        }
                        Some(Stmt::Return { value, line })
                    }
                    "raise" => {
                        self.bump();
                        let error = self.parse_expr()?;
                        if matches!(self.peek().kind, TokenKind::Semi) {
                            self.bump();
                        }
                        Some(Stmt::Raise { error, line })
                    }
                    "transaction" => {
                        self.bump();
                        let body_tokens = self.collect_brace_block()?;
                        let body = self.parse_stmt_list(body_tokens);
                        let mut on_abort = None;
                        let mut on_abort_param = None;
                        if self.at_ident("on_abort") {
                            self.bump();
                            // `on_abort(err)` 的参数
                            if matches!(self.peek().kind, TokenKind::LParen) {
                                self.bump();
                                let mut depth = 1;
                                while depth > 0 {
                                    match self.peek().kind {
                                        TokenKind::LParen => {
                                            depth += 1;
                                            self.bump();
                                        }
                                        TokenKind::RParen => {
                                            depth -= 1;
                                            self.bump();
                                        }
                                        TokenKind::Eof => break,
                                        _ => match self.expect_ident() {
                                            Some((n, _)) => on_abort_param = Some(n),
                                            None => {
                                                self.bump();
                                            }
                                        },
                                    }
                                }
                            }
                            if let Some(b) = self.parse_block() {
                                on_abort = Some(b);
                            }
                        }
                        Some(Stmt::Transaction {
                            body,
                            on_abort,
                            on_abort_param,
                            line,
                        })
                    }
                    "while" => {
                        self.bump();
                        let cond = self.parse_expr()?;
                        let body_tokens = self.collect_brace_block()?;
                        let body = self.parse_stmt_list(body_tokens);
                        Some(Stmt::While { cond, body, line })
                    }
                    "for" => {
                        self.bump();
                        let (var, _) = self.expect_ident()?;
                        if self.at_ident("in") {
                            self.bump();
                        }
                        let iter = self.parse_expr()?;
                        let body_tokens = self.collect_brace_block()?;
                        let body = self.parse_stmt_list(body_tokens);
                        Some(Stmt::For {
                            var,
                            iter,
                            body,
                            line,
                        })
                    }
                    "break" => {
                        self.bump();
                        if matches!(self.peek().kind, TokenKind::Semi) {
                            self.bump();
                        }
                        Some(Stmt::Break { line })
                    }
                    "continue" => {
                        self.bump();
                        if matches!(self.peek().kind, TokenKind::Semi) {
                            self.bump();
                        }
                        Some(Stmt::Continue { line })
                    }
                    _ => {
                        // 赋值语句：`x = expr;`（`==` 是独立 token EqEq，不会误判）。
                        if matches!(self.peek_at(1).kind, TokenKind::Equals) {
                            let name = kw.clone();
                            self.bump(); // 标识符
                            self.bump(); // `=`
                            let value = self.parse_expr()?;
                            if matches!(self.peek().kind, TokenKind::Semi) {
                                self.bump();
                            }
                            Some(Stmt::Assign { name, value, line })
                        } else {
                            self.parse_expr_stmt(line)
                        }
                    }
                }
            }
            _ => self.parse_expr_stmt(line),
        }
    }

    /// 解析表达式语句。
    fn parse_expr_stmt(&mut self, line: usize) -> Option<Stmt> {
        let expr = self.parse_expr()?;
        if matches!(self.peek().kind, TokenKind::Semi) {
            self.bump();
        }
        Some(Stmt::Expr { expr, line })
    }

    /// 读取类型文本，支持 `Option<Sku>`、`Result<A, B>`、`Id<Sku>` 等。
    /// 读一个可能带模块限定的标识符：`Qty` 或 `m.Qty`。
    fn read_qualified_ident(&mut self) -> Option<String> {
        let (mut out, _) = self.expect_ident()?;
        while matches!(self.peek().kind, TokenKind::Dot)
            && matches!(self.peek_at(1).kind, TokenKind::Ident(_))
        {
            self.bump(); // `.`
            let (seg, _) = self.expect_ident()?;
            out.push('.');
            out.push_str(&seg);
        }
        Some(out)
    }

    fn read_type_text(&mut self) -> String {
        let mut text = String::new();
        if matches!(self.peek().kind, TokenKind::Ident(_)) {
            match self.read_qualified_ident() {
                Some(s) => text.push_str(&s),
                None => return text,
            }
            if !matches!(self.peek().kind, TokenKind::Lt) {
                return text;
            }
            // 泛型：读入 `<...>`
            self.bump();
            text.push('<');
            let mut depth = 1i32;
            while depth > 0 {
                match &self.peek().kind {
                    TokenKind::Lt => {
                        depth += 1;
                        self.bump();
                    }
                    TokenKind::Gt => {
                        depth -= 1;
                        self.bump();
                        if depth == 0 {
                            break;
                        }
                    }
                    TokenKind::Ident(_) => {
                        // 泛型实参里也允许限定名：`Option<m.Qty>`、`Result<m.A, m.B>`。
                        if let Some(s) = self.read_qualified_ident() {
                            text.push_str(&s);
                        }
                        if depth == 1 && matches!(self.peek().kind, TokenKind::Comma) {
                            self.bump();
                            text.push_str(", ");
                        }
                    }
                    TokenKind::Comma => {
                        self.bump();
                        text.push_str(", ");
                    }
                    TokenKind::Eof => break,
                    _ => {
                        self.bump();
                    }
                }
            }
            text.push('>');
        }
        text
    }
}

// ---------- 块级解析辅助 ----------

fn parse_idempotency_block(
    tokens: &[Token],
    line: usize,
    appeared_after_context: bool,
) -> IdempotencyDecl {
    let mut decl = IdempotencyDecl {
        has_key: false,
        key_fields: Vec::new(),
        has_replay_previous: false,
        line,
        appeared_after_context,
    };
    let mut sub = Parser::new(tokens.to_vec());
    while !matches!(sub.peek().kind, TokenKind::Eof) {
        let (key, _) = match sub.expect_ident() {
            Some(v) => v,
            None => {
                sub.bump();
                continue;
            }
        };
        if matches!(sub.peek().kind, TokenKind::Colon) {
            sub.bump();
        }
        match key.as_str() {
            "key" => {
                decl.has_key = true;
                // `(a, b)`
                if matches!(sub.peek().kind, TokenKind::LParen) {
                    sub.bump();
                    loop {
                        match sub.peek().kind {
                            TokenKind::RParen => {
                                sub.bump();
                                break;
                            }
                            TokenKind::Comma => {
                                sub.bump();
                            }
                            TokenKind::Eof => break,
                            TokenKind::Ident(ref s) => {
                                let s = s.clone();
                                sub.bump();
                                decl.key_fields.push(s);
                            }
                            _ => {
                                sub.bump();
                            }
                        }
                    }
                }
            }
            "replay" => {
                // `return_previous_result`
                if let Some((v, _)) = sub.expect_ident() {
                    decl.has_replay_previous = v == "return_previous_result";
                }
            }
            _ => {
                // 其他键（match_fields / on_mismatch）跳过其值。
                skip_value(&mut sub);
            }
        }
    }
    decl
}

/// 跳过一个具名项的值（直到 `;` 或块尾）。
fn skip_value(sub: &mut Parser) {
    loop {
        match sub.peek().kind {
            TokenKind::Semi => {
                sub.bump();
                return;
            }
            TokenKind::Eof => return,
            TokenKind::LBrace => {
                sub.collect_brace_block();
                return;
            }
            TokenKind::LParen => {
                sub.bump();
                let mut depth = 1;
                while depth > 0 {
                    match sub.peek().kind {
                        TokenKind::LParen => {
                            depth += 1;
                            sub.bump();
                        }
                        TokenKind::RParen => {
                            depth -= 1;
                            sub.bump();
                        }
                        TokenKind::Eof => break,
                        _ => {
                            sub.bump();
                        }
                    }
                }
            }
            _ => {
                sub.bump();
            }
        }
    }
}

fn parse_context_bindings(tokens: &[Token]) -> Vec<ContextBinding> {
    let mut out = Vec::new();
    let mut sub = Parser::new(tokens.to_vec());
    while !matches!(sub.peek().kind, TokenKind::Eof) {
        let (name, line) = match sub.expect_ident() {
            Some(v) => v,
            None => {
                sub.bump();
                continue;
            }
        };
        // 可选的类型标注 `name: Option<Sku> = expr;`
        if matches!(sub.peek().kind, TokenKind::Colon) {
            sub.bump();
            let _ = sub.read_type_text();
        }
        let mut expr_text = String::new();
        if matches!(sub.peek().kind, TokenKind::Equals) {
            sub.bump();
            expr_text = read_expr_text(&mut sub);
        }
        if matches!(sub.peek().kind, TokenKind::Semi) {
            sub.bump();
        }
        let (entity, method) = extract_db_call(&expr_text);
        let args = extract_call_args(&expr_text);
        out.push(ContextBinding {
            name,
            expr_text,
            entity,
            method,
            args,
            line,
        });
    }
    out
}

/// 从表达式文本中提取调用实参（`db.X.get(a, b)` → `[("a", ""), ("b", "")]`）。
///
/// v0.1 只取位置参数的名字（值在 codegen 里从 AST 重新生成）。
fn extract_call_args(expr: &str) -> Vec<(String, String)> {
    let open = match expr.find('(') {
        Some(i) => i,
        None => return Vec::new(),
    };
    let close = match expr.rfind(')') {
        Some(i) if i > open => i,
        _ => return Vec::new(),
    };
    let inner = &expr[open + 1..close];
    inner
        .split(',')
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .map(|a| match a.split_once(':') {
            Some((n, v)) => (n.trim().to_string(), v.trim().to_string()),
            // 位置参数：名字本身就是表达式。
            None => (a.clone(), a.clone()),
        })
        .collect()
}

/// 从表达式文本中提取 `db.<Entity>.<method>` 形式的调用。
fn extract_db_call(expr: &str) -> (Option<String>, Option<String>) {
    let mut entity = None;
    let mut method = None;
    for (idx, c) in expr.char_indices() {
        if c != 'd' {
            continue;
        }
        if !expr[idx..].starts_with("db.") {
            continue;
        }
        let rest = &expr[idx + 3..];
        let ent_end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if ent_end == 0 {
            continue;
        }
        let ent = &rest[..ent_end];
        let after = &rest[ent_end..];
        if let Some(m) = after.strip_prefix('.') {
            let m_end = m
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(m.len());
            if m_end > 0 {
                method = Some(m[..m_end].to_string());
            }
        }
        entity = Some(ent.to_string());
        break;
    }
    (entity, method)
}

/// 读取一个表达式并重建为文本。
/// 重建规则：`db.Sku.get(sku_id)` 这类调用不得在 `.` 两侧加空格，
/// 否则后续 `db.<Entity>.<method>` 的文本提取会失败。
fn read_expr_text(sub: &mut Parser) -> String {
    let mut toks = Vec::new();
    loop {
        match &sub.peek().kind {
            TokenKind::Semi | TokenKind::Eof => break,
            _ => toks.push(sub.bump()),
        }
    }
    tokens_to_text(&toks)
}

/// 把 token 序列重建为文本。
///
/// 重建规则：`.` 两侧不留空格（否则 `db.Sku.get(...)` 会变成 `db . Sku . get(...)`，
/// 后续基于文本的 `db.<Entity>.<method>` 提取会失败）；
/// 其余标识符之间留一个空格。
fn tokens_to_text(toks: &[Token]) -> String {
    let mut out = String::new();
    let mut prev: Option<TokenKind> = None;
    for t in toks {
        let kind = t.kind.clone();
        let text = match &kind {
            TokenKind::Ident(s) => s.clone(),
            TokenKind::NumberLit(s) => s.clone(),
            TokenKind::StringLit(s) => format!("\"{}\"", s),
            TokenKind::Dot => ".".to_string(),
            TokenKind::DotDot => "..".to_string(),
            TokenKind::LParen => "(".to_string(),
            TokenKind::RParen => ")".to_string(),
            TokenKind::Comma => ",".to_string(),
            TokenKind::Colon => ":".to_string(),
            TokenKind::LBrace => "{".to_string(),
            TokenKind::RBrace => "}".to_string(),
            TokenKind::Arrow => "->".to_string(),
            TokenKind::FatArrow => "=>".to_string(),
            TokenKind::LBrack => "[".to_string(),
            TokenKind::RBrack => "]".to_string(),
            TokenKind::EqEq => "==".to_string(),
            TokenKind::Ge => ">=".to_string(),
            TokenKind::Le => "<=".to_string(),
            TokenKind::Ne => "!=".to_string(),
            TokenKind::AndAnd => "&&".to_string(),
            TokenKind::OrOr => "||".to_string(),
            TokenKind::Bang => "!".to_string(),
            TokenKind::Plus => "+".to_string(),
            TokenKind::Minus => "-".to_string(),
            TokenKind::Star => "*".to_string(),
            TokenKind::Slash => "/".to_string(),
            TokenKind::Percent => "%".to_string(),
            TokenKind::Lt => "<".to_string(),
            TokenKind::Gt => ">".to_string(),
            TokenKind::Semi => ";".to_string(),
            TokenKind::Equals => "=".to_string(),
            TokenKind::At => "@".to_string(),
            TokenKind::Bar => "|".to_string(),
            TokenKind::Eof => continue,
        };
        let need_space = match prev {
            None => false,
            Some(TokenKind::Dot) => false,
            Some(TokenKind::LParen) => false,
            Some(TokenKind::Lt) => false,
            Some(_) => !matches!(
                kind,
                TokenKind::Dot
                    | TokenKind::LParen
                    | TokenKind::RParen
                    | TokenKind::Comma
                    | TokenKind::Semi
            ),
        };
        if need_space {
            out.push(' ');
        }
        out.push_str(&text);
        prev = Some(kind);
    }
    out
}

fn parse_contract_block(tokens: &[Token]) -> ContractDecl {
    let mut decl = ContractDecl::default();
    let mut sub = Parser::new(tokens.to_vec());
    while !matches!(sub.peek().kind, TokenKind::Eof) {
        let (kw, _) = match sub.expect_ident() {
            Some(v) => v,
            None => {
                sub.bump();
                continue;
            }
        };
        match kw.as_str() {
            "requires" => {
                let line = sub.peek().line;
                let text = read_paren_expr(&mut sub);
                decl.requires.push(RequireDecl {
                    comparison: parse_comparison(&text),
                    text,
                    line,
                });
            }
            "checks" => {
                if let Some(b) = sub.collect_brace_block() {
                    let mut csub = Parser::new(b);
                    while !matches!(csub.peek().kind, TokenKind::Eof) {
                        let text = read_expr_text(&mut csub);
                        if !text.is_empty() {
                            decl.checks.push(text);
                        }
                        if matches!(csub.peek().kind, TokenKind::Semi) {
                            csub.bump();
                        }
                    }
                }
            }
            "ensures" => {
                let line = sub.peek().line;
                let text = read_paren_expr(&mut sub);
                let is_err_branch = text.contains("is_err()");
                let preserves_before = contains_before_ref(&text);
                decl.after_refs.extend(extract_after_refs(&text, line));
                if is_err_branch && preserves_before {
                    decl.err_ensures_preserves_before = true;
                }
                decl.ensures.push(EnsureDecl {
                    text,
                    line,
                    is_err_branch,
                    preserves_before,
                });
            }
            _ => {
                skip_value(&mut sub);
            }
        }
    }
    decl
}

/// 读取 `(...)` 内的表达式文本。
fn read_paren_expr(sub: &mut Parser) -> String {
    if !matches!(sub.peek().kind, TokenKind::LParen) {
        return String::new();
    }
    sub.bump();
    let mut depth = 1i32;
    let mut toks: Vec<Token> = Vec::new();
    while depth > 0 {
        match &sub.peek().kind {
            TokenKind::Eof => break,
            TokenKind::LParen => {
                depth += 1;
                toks.push(sub.bump());
            }
            TokenKind::RParen => {
                depth -= 1;
                if depth == 0 {
                    sub.bump();
                    break;
                }
                toks.push(sub.bump());
            }
            _ => toks.push(sub.bump()),
        }
    }
    tokens_to_text(&toks)
}

/// 把 `a OP b` 形式的文本解析为结构化比较式；不是简单比较时返回 `None`。
fn parse_comparison(text: &str) -> Option<Comparison> {
    // 按运算符切分。注意顺序：`>=`/`<=` 必须先于 `>`/`<`。
    const OPS: &[(&str, CmpOp)] = &[
        (">=", CmpOp::Ge),
        ("<=", CmpOp::Le),
        ("==", CmpOp::Eq),
        ("!=", CmpOp::Ne),
        (">", CmpOp::Gt),
        ("<", CmpOp::Lt),
    ];
    for (sym, op) in OPS {
        if let Some(idx) = text.find(sym) {
            let lhs = parse_operand(&text[..idx]);
            let rhs = parse_operand(&text[idx + sym.len()..]);
            if matches!(lhs, Operand::Unsupported) || matches!(rhs, Operand::Unsupported) {
                return None;
            }
            return Some(Comparison { lhs, op: *op, rhs });
        }
    }
    None
}

/// 把一段文本解析为操作数。
fn parse_operand(text: &str) -> Operand {
    // 去掉空白：词法把 `-1` 切成 `-` 与 `1` 两个 token，重建文本时会出现 `- 1`。
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if t.is_empty() {
        return Operand::Unsupported;
    }
    if let Ok(n) = t.parse::<i64>() {
        return Operand::Literal(n);
    }
    // 只允许标识符与点号连接的字段路径。
    let ok = t
        .split('.')
        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || c == '_'));
    if ok {
        Operand::Ident(t)
    } else {
        Operand::Unsupported
    }
}

/// 文本中是否引用了 `*_before` 快照。
fn contains_before_ref(text: &str) -> bool {
    let bytes: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_char(bytes[i]) && (i == 0 || !is_ident_char(bytes[i - 1])) {
            let start = i;
            while i < bytes.len() && is_ident_char(bytes[i]) {
                i += 1;
            }
            let word: String = bytes[start..i].iter().collect();
            if word.ends_with("_before") {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

/// 从文本中提取 `X_after` / `X_after.field` 引用。
fn extract_after_refs(text: &str, line: usize) -> Vec<AfterRef> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if is_ident_char(chars[i]) && (i == 0 || !is_ident_char(chars[i - 1])) {
            let start = i;
            while i < chars.len() && is_ident_char(chars[i]) {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if let Some(base) = word.strip_suffix("_after") {
                if base.is_empty() {
                    continue;
                }
                // 可选的 `.field`
                let mut field = None;
                if i < chars.len() && chars[i] == '.' {
                    let fs = i + 1;
                    let mut j = fs;
                    while j < chars.len() && is_ident_char(chars[j]) {
                        j += 1;
                    }
                    if j > fs {
                        field = Some(chars[fs..j].iter().collect::<String>());
                        i = j;
                    }
                }
                out.push(AfterRef {
                    base: base.to_string(),
                    field,
                    line,
                });
            }
        } else {
            i += 1;
        }
    }
    out
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn parse_effects_block(tokens: &[Token]) -> Vec<EffectDecl> {
    let mut out = Vec::new();
    let mut sub = Parser::new(tokens.to_vec());
    while !matches!(sub.peek().kind, TokenKind::Eof) {
        let (kind, line) = match sub.expect_ident() {
            Some(v) => v,
            None => {
                sub.bump();
                continue;
            }
        };
        if matches!(sub.peek().kind, TokenKind::Colon) {
            sub.bump();
        }
        // 形如 `read(db.Sku, by: x)` / `write(db.Sku, by: x, max_rows: 1, versioned)` /
        // `emit(event.StockReserved(a, b), delivery: outbox)`
        let mut target = String::new();
        let mut max_rows = None;
        let mut versioned = false;
        if matches!(sub.peek().kind, TokenKind::LParen) {
            let args = match sub.collect_paren_block() {
                Some(a) => a,
                None => {
                    continue;
                }
            };
            let parts = split_top_level_commas(&args);
            if let Some(first) = parts.first() {
                target = dotted_path_text(first);
            }
            for part in parts.iter().skip(1) {
                let (key, value) = split_named_arg(part);
                match key.as_str() {
                    "max_rows" => max_rows = value.parse::<u32>().ok(),
                    "versioned" => versioned = true,
                    _ => {}
                }
            }
            // `versioned` 也可能作为独立的裸标志出现在参数列表中。
            if !versioned {
                for part in parts.iter().skip(1) {
                    if let Some(TokenKind::Ident(s)) = part.first().map(|t| &t.kind) {
                        if s == "versioned" {
                            versioned = true;
                        }
                    }
                }
            }
        }
        if matches!(sub.peek().kind, TokenKind::Semi) {
            sub.bump();
        }
        out.push(EffectDecl {
            kind,
            target,
            max_rows,
            versioned,
            line,
        });
    }
    out
}

/// 按顶层逗号切分 token 序列（括号与尖括号内的逗号不切）。
fn split_top_level_commas(tokens: &[Token]) -> Vec<Vec<Token>> {
    let mut out: Vec<Vec<Token>> = Vec::new();
    let mut cur: Vec<Token> = Vec::new();
    let mut depth = 0i32;
    for t in tokens {
        match &t.kind {
            TokenKind::LParen | TokenKind::LBrack | TokenKind::Lt => {
                depth += 1;
                cur.push(t.clone());
            }
            TokenKind::RParen | TokenKind::RBrack | TokenKind::Gt => {
                depth -= 1;
                cur.push(t.clone());
            }
            TokenKind::Comma if depth == 0 => {
                out.push(std::mem::take(&mut cur));
            }
            _ => cur.push(t.clone()),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 把 `a.b.c` 形式的 token 序列转为文本。
fn dotted_path_text(tokens: &[Token]) -> String {
    let mut out = String::new();
    for t in tokens {
        match &t.kind {
            TokenKind::Ident(s) => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(s);
            }
            TokenKind::Dot => {}
            _ => break,
        }
    }
    out
}

/// 把 `key: value` 形式的 token 序列拆成 (key, value)。
/// 没有冒号时 key 为空串。
fn split_named_arg(tokens: &[Token]) -> (String, String) {
    if tokens.is_empty() {
        return (String::new(), String::new());
    }
    let mut depth = 0i32;
    for (i, t) in tokens.iter().enumerate() {
        match &t.kind {
            TokenKind::LParen | TokenKind::LBrack | TokenKind::Lt => depth += 1,
            TokenKind::RParen | TokenKind::RBrack | TokenKind::Gt => depth -= 1,
            TokenKind::Colon if depth == 0 => {
                let key = match tokens[0].kind {
                    TokenKind::Ident(ref s) => s.clone(),
                    _ => String::new(),
                };
                let value = tokens_to_text(&tokens[i + 1..]);
                return (key, value);
            }
            _ => {}
        }
    }
    (String::new(), tokens_to_text(tokens))
}

/// 扫描 `impl` 块，抽取写调用、outbox 调用、状态跃迁与事务块。
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;

    fn parse(src: &str) -> ProgramAst {
        Parser::new(Lexer::new(src).tokenize()).parse_program()
    }

    #[test]
    fn parses_type_declarations() {
        let ast = parse("type Quantity = Int(min: 1, max: 100);");
        assert_eq!(ast.types.len(), 1);
        assert_eq!(ast.types[0].name, "Quantity");
        match &ast.types[0].kind {
            TypeKind::Int { min, max } => {
                assert_eq!(*min, Some(1));
                assert_eq!(*max, Some(100));
            }
            other => panic!("期望 Int, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_id_and_alias_and_decimal_types() {
        let ast = parse(
            "type SkuId = Id<Sku>; type A = Quantity; type M = Decimal(cur: CNY, scale: 2, min: 0);",
        );
        assert_eq!(ast.types.len(), 3);
        assert!(matches!(&ast.types[0].kind, TypeKind::Id { entity } if entity == "Sku"));
        assert!(matches!(&ast.types[1].kind, TypeKind::Alias { target } if target == "Quantity"));
        match &ast.types[2].kind {
            TypeKind::Decimal {
                currency,
                scale,
                min,
                ..
            } => {
                assert_eq!(currency, "CNY");
                assert_eq!(*scale, 2);
                assert_eq!(*min, Some(0));
            }
            other => panic!("期望 Decimal, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_schema_block() {
        let ast = parse("schema { Sku { id: SkuId; available_qty: StockQty; } }");
        assert_eq!(ast.schemas.len(), 1);
        assert_eq!(ast.schemas[0].entity, "Sku");
        assert_eq!(ast.schemas[0].fields.len(), 2);
        assert_eq!(ast.schemas[0].fields[1].name, "available_qty");
        assert_eq!(ast.schemas[0].fields[1].ty, "StockQty");
    }

    #[test]
    fn parses_state_with_variants_and_transitions() {
        let ast = parse("state S { Pending; Reserved; transitions { Pending -> Reserved; } }");
        assert_eq!(ast.states.len(), 1);
        assert_eq!(
            ast.states[0].variants,
            vec!["Pending".to_string(), "Reserved".to_string()]
        );
        assert_eq!(ast.states[0].transitions.len(), 1);
        assert_eq!(ast.states[0].transitions[0].from, "Pending");
        assert_eq!(ast.states[0].transitions[0].to, "Reserved");
    }

    #[test]
    fn unclosed_brace_does_not_panic() {
        let _ = parse("state S { Pending; transitions { Pending -> Reserved;");
    }

    #[test]
    fn unknown_top_level_construct_is_skipped() {
        let ast = parse("weird stuff ; type Q = Int(min: 0);");
        assert_eq!(ast.types.len(), 1);
    }

    #[test]
    fn parses_full_rule_with_all_blocks() {
        let src = r#"
        rule ReserveStock(
          sku_id: SkuId,
          order_id: OrderId,
          qty: Quantity
        ): Result<ReservationStatus, ReserveError> {
          intent { "锁定库存" }
          idempotency {
            key: (order_id, sku_id);
            match_fields: [qty];
            replay: return_previous_result;
          }
          context {
            sku_before: Option<Sku> = db.Sku.get(sku_id);
          }
          contract {
            requires(qty >= 1);
            checks { sku_before.is_some(); }
            ensures(result.is_ok() implies sku_after.available_qty == sku_before.available_qty - qty);
          }
          effects {
            read(db.Sku, by: sku_id);
            write(db.Sku, by: sku_id, max_rows: 1, versioned);
            emit(event.StockReserved(order_id, sku_id, qty), delivery: outbox);
          }
          impl @ai {
            let sku = sku_before.unwrap();
            transaction {
              db.Sku.set_available(id: sku_id, available_qty: next_qty, expected_version: sku.version)
                or raise ReserveError.Conflict;
              outbox.enqueue(event.StockReserved(order_id, sku_id, qty)) or raise ReserveError.OutboxFailed;
            } on_abort(err) {
              return Err(err);
            }
            transition(res.status, ReservationStatus.Reserved, expected_version: res.version);
          }
        }
        "#;
        let ast = parse(src);
        assert_eq!(ast.rules.len(), 1);
        let r = &ast.rules[0];
        assert_eq!(r.name, "ReserveStock");
        assert_eq!(r.params.len(), 3);
        assert_eq!(r.params[2].name, "qty");
        assert_eq!(r.params[2].ty, "Quantity");
        assert_eq!(
            r.return_type.as_deref(),
            Some("Result<ReservationStatus, ReserveError>")
        );
        assert!(r.intent.is_some());
        let idem = r.idempotency.as_ref().expect("idempotency");
        assert!(idem.has_key);
        assert_eq!(
            idem.key_fields,
            vec!["order_id".to_string(), "sku_id".to_string()]
        );
        assert!(idem.has_replay_previous);
        assert_eq!(r.context_bindings.len(), 1);
        assert_eq!(r.context_bindings[0].name, "sku_before");
        assert_eq!(r.context_bindings[0].entity.as_deref(), Some("Sku"));
        let c = r.contract.as_ref().expect("contract");
        assert_eq!(c.requires.len(), 1);
        assert_eq!(c.checks.len(), 1);
        assert_eq!(c.ensures.len(), 1);
        assert_eq!(c.after_refs.len(), 1);
        assert_eq!(c.after_refs[0].base, "sku");
        assert_eq!(c.after_refs[0].field.as_deref(), Some("available_qty"));
        assert_eq!(r.effects.len(), 3);
        assert_eq!(r.effects[0].kind, "read");
        assert_eq!(r.effects[1].kind, "write");
        assert_eq!(r.effects[1].target, "db.Sku");
        assert_eq!(r.effects[1].max_rows, Some(1));
        assert!(r.effects[1].versioned);
        assert_eq!(r.effects[2].kind, "emit");
        // 实现细节改为从 AST 抽取（语义等价）。
        let db_calls = crate::checks::extract::collect_db_calls(&r.impl_body);
        assert_eq!(db_calls.len(), 1);
        assert_eq!(db_calls[0].entity, "Sku");
        assert_eq!(db_calls[0].method, "set_available");
        assert!(db_calls[0]
            .args
            .iter()
            .any(|(n, v)| n == "available_qty" && v == "next_qty"));
        let outbox_calls = crate::checks::extract::collect_outbox_calls(&r.impl_body);
        assert_eq!(outbox_calls.len(), 1);
        assert_eq!(outbox_calls[0].event_name, "StockReserved");
        let transactions = crate::checks::extract::collect_transactions(&r.impl_body);
        assert_eq!(transactions.len(), 1);
        assert!(transactions[0].has_on_abort);
        assert!(!transactions[0].has_direct_return);
        let transitions = crate::checks::extract::collect_transition_calls(&r.impl_body);
        assert_eq!(transitions.len(), 1);
        assert_eq!(transitions[0].target_state, "ReservationStatus.Reserved");
        assert!(transitions[0].has_concurrency_guard);
    }

    #[test]
    fn transaction_direct_return_is_detected_but_on_abort_return_is_not() {
        let src = r#"
        rule Bad() {
          impl @ai {
            transaction {
              db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
              return Err(ReserveError.X);
            } on_abort(err) { return Err(err); }
          }
        }
        "#;
        let ast = parse(src);
        let txs = crate::checks::extract::collect_transactions(&ast.rules[0].impl_body);
        let tx = &txs[0];
        assert!(tx.has_direct_return);
        assert!(tx.has_on_abort);
    }

    #[test]
    fn rule_without_impl_block_parses() {
        let ast = parse("rule A() { effects { write(db.Sku, by: sku_id); } }");
        assert_eq!(ast.rules.len(), 1);
        assert_eq!(ast.rules[0].effects.len(), 1);
    }
}

#[cfg(test)]
mod regression_tests {
    use super::*;
    use crate::lexer::Lexer;

    fn parse(src: &str) -> ProgramAst {
        Parser::new(Lexer::new(src).tokenize()).parse_program()
    }

    #[test]
    fn closure_return_is_not_a_transaction_return() {
        let src = r#"
        rule A() {
          impl @ai {
            transaction {
              let f = |x| { return x; };
              db.Sku.set_x(id: sku_id);
            } on_abort(err) { return Err(err); }
          }
        }
        "#;
        let ast = parse(src);
        let txs = crate::checks::extract::collect_transactions(&ast.rules[0].impl_body);
        assert_eq!(txs.len(), 1);
        assert!(
            !txs[0].has_direct_return,
            "闭包内的 return 不应算作事务的直接 return"
        );
    }

    #[test]
    fn nested_transaction_return_does_not_taint_outer_transaction() {
        let src = r#"
        rule A() {
          impl @ai {
            transaction {
              transaction {
                db.Sku.set_x(id: sku_id);
              } on_abort(e) { return Err(e); }
            } on_abort(e) { return Err(e); }
          }
        }
        "#;
        let ast = parse(src);
        let txs = crate::checks::extract::collect_transactions(&ast.rules[0].impl_body);
        assert_eq!(txs.len(), 2);
        assert!(!txs[0].has_direct_return, "外层事务不应被内层污染");
        assert!(txs[0].has_on_abort);
    }
}

#[cfg(test)]
mod requires_tests {
    use super::*;
    use crate::lexer::Lexer;

    fn parse(src: &str) -> ProgramAst {
        Parser::new(Lexer::new(src).tokenize()).parse_program()
    }

    #[test]
    fn parses_requires_into_structured_comparison() {
        let src = r#"
        rule A(qty: Quantity) {
          contract { requires(qty >= 1); }
          impl @ai {}
        }
        "#;
        let ast = parse(src);
        let c = ast.rules[0].contract.as_ref().unwrap();
        assert_eq!(c.requires.len(), 1);
        let r = &c.requires[0];
        assert_eq!(r.text, "qty >= 1");
        let cmp = r.comparison.as_ref().expect("应解析为比较式");
        assert_eq!(cmp.lhs, Operand::Ident("qty".to_string()));
        assert_eq!(cmp.op, CmpOp::Ge);
        assert_eq!(cmp.rhs, Operand::Literal(1));
    }

    #[test]
    fn parses_requires_with_field_path_as_ident_operand() {
        let src = r#"
        rule A() {
          contract { requires(sku_before.available_qty >= 10); }
          impl @ai {}
        }
        "#;
        let ast = parse(src);
        let c = ast.rules[0].contract.as_ref().unwrap();
        let cmp = c.requires[0].comparison.as_ref().expect("应解析为比较式");
        assert_eq!(
            cmp.lhs,
            Operand::Ident("sku_before.available_qty".to_string())
        );
        assert_eq!(cmp.rhs, Operand::Literal(10));
    }

    #[test]
    fn parses_non_comparison_requires_as_unsupported() {
        let src = r#"
        rule A() {
          contract { requires(is_valid(qty)); }
          impl @ai {}
        }
        "#;
        let ast = parse(src);
        let c = ast.rules[0].contract.as_ref().unwrap();
        assert!(c.requires[0].comparison.is_none());
        assert_eq!(c.requires[0].text, "is_valid(qty)");
    }
}

#[cfg(test)]
mod expr_tests {
    use super::*;
    use crate::lexer::Lexer;

    fn parse_expr_of(src: &str) -> Expr {
        let mut p = Parser::new(Lexer::new(src).tokenize());
        p.parse_expr().expect("应解析出表达式")
    }

    #[test]
    fn parses_arithmetic_with_precedence() {
        let e = parse_expr_of("1 + 2 * 3");
        // 期望 1 + (2 * 3)
        match e {
            Expr::Binary { op, lhs, rhs } => {
                assert_eq!(op, BinOp::Add);
                assert!(matches!(*lhs, Expr::IntLiteral(1)));
                assert!(matches!(*rhs, Expr::Binary { op: BinOp::Mul, .. }));
            }
            other => panic!("期望 Binary, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_field_and_method_call() {
        let e = parse_expr_of("sku.available_qty.checked_sub(qty)");
        match e {
            Expr::MethodCall {
                receiver,
                method,
                args,
            } => {
                assert_eq!(method, "checked_sub");
                assert_eq!(args.len(), 1);
                assert!(matches!(*receiver, Expr::Field { .. }));
            }
            other => panic!("期望 MethodCall, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_named_arguments() {
        let e = parse_expr_of("f(a, key: v)");
        match e {
            Expr::Call { args, .. } => {
                assert_eq!(args.len(), 2);
                match &args[1] {
                    Arg::Named { name, .. } => assert_eq!(name, "key"),
                    other => panic!("期望具名实参, 得到 {:?}", other),
                }
            }
            other => panic!("期望 Call, 得到 {:?}", other),
        }
    }

    #[test]
    fn parses_path_with_multiple_segments() {
        let e = parse_expr_of("ReservationStatus.Reserved");
        assert_eq!(
            e.path(),
            Some(&["ReservationStatus".to_string(), "Reserved".to_string()][..])
        );
    }

    #[test]
    fn parses_unary_minus_on_literal() {
        let e = parse_expr_of("-1");
        match e {
            Expr::Unary { op, operand } => {
                assert_eq!(op, UnOp::Neg);
                assert!(matches!(*operand, Expr::IntLiteral(1)));
            }
            other => panic!("期望 Unary, 得到 {:?}", other),
        }
    }
}

#[cfg(test)]
mod impl_body_tests {
    use super::*;
    use crate::lexer::Lexer;

    fn parse(src: &str) -> ProgramAst {
        Parser::new(Lexer::new(src).tokenize()).parse_program()
    }

    #[test]
    fn rule_impl_body_is_parsed_into_statements() {
        let src = r#"
        rule A() {
          impl @ai {
            let sku = sku_before.unwrap();
            transaction {
              db.Sku.set_available(id: sku_id) or raise ReserveError.Conflict;
            } on_abort(err) { return Err(err); }
            return Ok(ReservationStatus.Reserved);
          }
        }
        "#;
        let ast = parse(src);
        let body = &ast.rules[0].impl_body;
        assert_eq!(body.len(), 3, "得到 {:?}", body);
        assert!(matches!(&body[0], Stmt::Let { name, .. } if name == "sku"));
        assert!(matches!(&body[1], Stmt::Transaction { .. }));
        assert!(matches!(&body[2], Stmt::Return { .. }));
    }

    #[test]
    fn impl_body_keeps_rule_when_body_is_empty() {
        let src = "rule A() { impl @ai { } }";
        let ast = parse(src);
        assert_eq!(ast.rules.len(), 1);
        assert!(ast.rules[0].impl_body.is_empty());
    }
}

#[cfg(test)]
mod or_handler_tests {
    use super::*;
    use crate::lexer::Lexer;

    fn stmts_of(src: &str) -> Vec<Stmt> {
        let tokens = Lexer::new(src).tokenize();
        Parser::new(tokens.clone()).parse_stmt_list(tokens)
    }

    #[test]
    fn or_handler_attaches_in_let_initializer() {
        // `let x = e or { ... }` —— or 处理必须挂在表达式层，否则会被拆成三条语句。
        let stmts = stmts_of("let x = f(y) or { return Err(E); };");
        assert_eq!(stmts.len(), 1, "得到 {:#?}", stmts);
        match &stmts[0] {
            Stmt::Let { init, .. } => {
                assert!(matches!(init, Expr::Or { .. }), "得到 {:?}", init);
            }
            other => panic!("期望 Let, 得到 {:?}", other),
        }
    }

    #[test]
    fn or_raise_attaches_in_expression_statement() {
        let stmts = stmts_of("db.Sku.set_x(id: id) or raise E;");
        assert_eq!(stmts.len(), 1, "得到 {:#?}", stmts);
        match &stmts[0] {
            Stmt::Expr { expr, .. } => {
                assert!(matches!(expr, Expr::Or { .. }), "得到 {:?}", expr);
            }
            other => panic!("期望 Expr, 得到 {:?}", other),
        }
    }

    #[test]
    fn match_expression_is_parsed_with_fat_arrow() {
        let stmts = stmts_of("let sku = match (x) { Some(s) => s, None => return Err(E), };");
        assert_eq!(stmts.len(), 1, "得到 {:#?}", stmts);
        match &stmts[0] {
            Stmt::Let { init, .. } => {
                let arms = match init {
                    Expr::Match { arms, .. } => arms,
                    other => panic!("期望 Match, 得到 {:?}", other),
                };
                assert_eq!(arms.len(), 2);
            }
            other => panic!("期望 Let, 得到 {:?}", other),
        }
    }
}

#[cfg(test)]
mod enum_tests {
    use super::*;
    use crate::lexer::Lexer;

    fn parse(src: &str) -> ProgramAst {
        Parser::new(Lexer::new(src).tokenize()).parse_program()
    }

    #[test]
    fn parses_enum_declaration() {
        let src = "enum ReserveError { SkuNotFound; InsufficientStock; Conflict; }";
        let ast = parse(src);
        assert_eq!(ast.enums.len(), 1);
        assert_eq!(ast.enums[0].name, "ReserveError");
        assert_eq!(
            ast.enums[0].variants,
            vec![
                "SkuNotFound".to_string(),
                "InsufficientStock".to_string(),
                "Conflict".to_string()
            ]
        );
    }

    #[test]
    fn enum_with_unknown_member_does_not_panic() {
        let _ = parse("enum E { A; ; }");
    }
}
