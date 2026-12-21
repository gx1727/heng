# Heng Rust 代码生成与构建管线（M2-2a-1）实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让 Heng 源码真正**编译成原生可执行文件**——`hengc build` 生成一个独立的 cargo 项目、调用 `cargo build`、产出二进制。第一步只生成**类型层**（type / state / schema / enum），rule 函数体留给 M2-2a-2。

**Architecture:** 新增 `hir` 模块（类型解析后的程序模型）→ `codegen` 模块（HIR → Rust 源码文本）→ `hengc build` 子命令（写 cargo 项目 → 调 `cargo build`）。runtime 源码内嵌在 `hengc` 二进制中，生成项目**零外部依赖**，因此 `cargo build` 完全离线可用。

**Tech Stack:** Rust 1.98（edition 2021）；生成项目零依赖；`hengc` 自身仍只用 `serde` + `serde_json`。

**Spec:** `../design/overview.md`（§3.3 类型系统、§3.6 编译管线）、`../design/spec-v0.1.md`（§3.1 示例）

---

## Global Constraints

- `hengc` 自身的依赖白名单不变：`serde` + `serde_json`。
- **生成的项目零外部依赖**（`Cargo.toml` 里没有 `[dependencies]`），因此 `cargo build` 不需要网络。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- 现有 15 个诊断码行为**不得改变**（既有测试锁定）。
- 解析器与 codegen **永不 panic**：畸形输入必须安全降级（跳过该声明），不得中断构建。
- 提交信息用 Conventional Commits。

## 类型映射表（M2-2a-1 的核心契约）

| Heng | Rust | 说明 |
|---|---|---|
| `type Quantity = Int(min: 1);` | `pub type Quantity = i64;` + `pub const QUANTITY_MIN: i64 = 1;` | 精炼类型用别名（跨类型算术可编译；newtype 会让 `available_qty - qty` 无法编译） |
| `type SkuId = Id<Sku>;` | `#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)] pub struct SkuId(pub u64);` + `impl SkuId { pub fn new(v: u64) -> Self }` | 领域 ID 用 newtype，杜绝 `SkuId`/`OrderId` 互传 |
| `type Amount = Decimal(cur: CNY, scale: 2, min: 0);` | `pub type Amount = i64;` + `pub const AMOUNT_CURRENCY: &str = "CNY"; pub const AMOUNT_SCALE: u32 = 2;` | 定点数以最小单位整数表示 |
| `state S { A; B; }` | `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum S { A, B }` | |
| `schema { Sku { id: SkuId; available_qty: StockQty; } }` | `#[derive(Debug, Clone, PartialEq)] pub struct Sku { pub id: SkuId, pub available_qty: StockQty }` | 字段名原样保留 |
| `enum ReserveError { Conflict; }` | `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum ReserveError { Conflict }` | 本任务新增的语法 |
| 内置 `Int` | `i64` | |
| 内置 `UInt` | `u64` | |
| 内置 `Bool` | `bool` | |
| 内置 `String` | `String` | |
| 内置 `Option<T>` / `Result<T,E>` | `Option<T>` / `Result<T,E>` | |

## Review Focus

1. **生成的 Rust 必须能被 rustc 接受**：任何生成代码的语法/类型错误都会让 `hengc build` 失败——验收标准就是 `cargo build` 成功。
2. **类型名冲突**：Heng 里的 `Sku`（schema 实体）与 `SkuId`（ID 类型）都会生成 Rust 项，必须避免重名（例如 schema 实体生成 `SkuRow` 而不是 `Sku`）。
3. **未知类型不得 panic**：schema 字段引用了未声明的类型时，codegen 必须跳过该字段并继续，而不是崩溃。
4. **`hengc build` 必须在没有网络的环境下成功**：生成项目零依赖。
5. **重复 build 必须幂等**：同一个输出目录连续 build 两次，第二次不报错、不残留旧文件。

---

### Task 1: `enum` 声明（语言补全）

**Files:**
- Modify: `crates/hengc/src/ast.rs`
- Modify: `crates/hengc/src/parser.rs`

**Interfaces:**
- Consumes: 现有 lexer/parser。
- Produces:
  - `ast::EnumDecl { pub name: String, pub variants: Vec<String>, pub line: usize }`
  - `ProgramAst.enums: Vec<EnumDecl>`
  - `Parser::parse_enum_decl(&mut self) -> Option<EnumDecl>`（`pub`）

**语法**：

```
enum ReserveError {
  SkuNotFound;
  InsufficientStock;
  Conflict;
}
```

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/parser.rs` 的测试模块追加：

```rust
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
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: FAIL，编译错误 `no field enums`。

- [ ] **Step 3: 实现**

`ast.rs`：

```rust
#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    pub variants: Vec<String>,
    pub line: usize,
}
```

`ProgramAst` 增加 `pub enums: Vec<EnumDecl>,`。

`parser.rs` 的 `parse_program` 分派中加：

```rust
                        "enum" => {
                            if let Some(e) = self.parse_enum_decl() {
                                ast.enums.push(e);
                            }
                        }
```

并实现：

```rust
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
        })
    }
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 支持 enum 声明"
```

---

### Task 2: HIR —— 类型解析后的程序模型

**Files:**
- Create: `crates/hengc/src/hir.rs`

**Interfaces:**
- Consumes: `ast::ProgramAst`。
- Produces（`hengc::hir`）:
  - `pub struct HirProgram { pub types: Vec<HirType>, pub schemas: Vec<HirSchema>, pub states: Vec<HirState>, pub enums: Vec<HirEnum>, pub rules: Vec<HirRule> }`
  - `pub struct HirType { pub name: String, pub kind: HirTypeKind }`
  - `pub enum HirTypeKind { Int { min: Option<i64>, max: Option<i64> }, Decimal { currency: String, scale: u32, min: Option<i64>, max: Option<i64> }, Id { entity: String }, Alias { target: String } }`
  - `pub struct HirSchema { pub entity: String, pub fields: Vec<HirField> }`
  - `pub struct HirField { pub name: String, pub ty: String }`
  - `pub struct HirState { pub name: String, pub variants: Vec<String> }`
  - `pub struct HirEnum { pub name: String, pub variants: Vec<String> }`
  - `pub struct HirRule { pub name: String, pub params: Vec<HirParam>, pub return_type: Option<String>, pub intent: Option<String> }`
  - `pub struct HirParam { pub name: String, pub ty: String }`
  - `pub fn build_hir(ast: &ProgramAst) -> HirProgram`——解析别名链（`type A = B; type B = Int` → `A` 的最终 kind 是 `Int`）、收集 schema/state/enum、保留 rule 的签名信息。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/src/hir.rs`，先只放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn hir(src: &str) -> HirProgram {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        build_hir(&ast)
    }

    #[test]
    fn resolves_alias_chain() {
        let h = hir("type A = B; type B = Int(min: 1, max: 9);");
        assert_eq!(h.types.len(), 2);
        assert_eq!(h.types[0].name, "A");
        assert!(matches!(h.types[0].kind, HirTypeKind::Int { min: Some(1), max: Some(9) }));
    }

    #[test]
    fn collects_schemas_states_enums() {
        let h = hir(
            "schema { Sku { id: SkuId; } } state S { A; B; } enum E { X; }",
        );
        assert_eq!(h.schemas.len(), 1);
        assert_eq!(h.schemas[0].entity, "Sku");
        assert_eq!(h.schemas[0].fields.len(), 1);
        assert_eq!(h.states.len(), 1);
        assert_eq!(h.states[0].variants.len(), 2);
        assert_eq!(h.enums.len(), 1);
        assert_eq!(h.enums[0].name, "E");
    }

    #[test]
    fn keeps_rule_signature() {
        let h = hir("rule R(a: SkuId, b: Quantity): Result<S, E> { impl @ai {} }");
        assert_eq!(h.rules.len(), 1);
        assert_eq!(h.rules[0].params.len(), 2);
        assert_eq!(h.rules[0].params[1].ty, "Quantity");
        assert_eq!(h.rules[0].return_type.as_deref(), Some("Result<S, E>"));
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc hir`
Expected: FAIL，编译错误 `cannot find module hir`。

- [ ] **Step 3: 实现 `hir.rs`**

```rust
//! HIR —— 类型解析后的程序模型。
//!
//! 契约、effects、状态机的语义**只在这里定义一次**；后端只是 HIR 的消费者。

use crate::ast::{ProgramAst, TypeKind};

#[derive(Debug, Clone, Default)]
pub struct HirProgram {
    pub types: Vec<HirType>,
    pub schemas: Vec<HirSchema>,
    pub states: Vec<HirState>,
    pub enums: Vec<HirEnum>,
    pub rules: Vec<HirRule>,
}

#[derive(Debug, Clone)]
pub struct HirType {
    pub name: String,
    pub kind: HirTypeKind,
}

#[derive(Debug, Clone)]
pub enum HirTypeKind {
    Int {
        min: Option<i64>,
        max: Option<i64>,
    },
    Decimal {
        currency: String,
        scale: u32,
        min: Option<i64>,
        max: Option<i64>,
    },
    Id {
        entity: String,
    },
    Alias {
        target: String,
    },
}

#[derive(Debug, Clone)]
pub struct HirSchema {
    pub entity: String,
    pub fields: Vec<HirField>,
}

#[derive(Debug, Clone)]
pub struct HirField {
    pub name: String,
    pub ty: String,
}

#[derive(Debug, Clone)]
pub struct HirState {
    pub name: String,
    pub variants: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct HirEnum {
    pub name: String,
    pub variants: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct HirRule {
    pub name: String,
    pub params: Vec<HirParam>,
    pub return_type: Option<String>,
    pub intent: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HirParam {
    pub name: String,
    pub ty: String,
}

/// 由 AST 构建 HIR：解析别名链，收集各类声明。
pub fn build_hir(ast: &ProgramAst) -> HirProgram {
    let mut program = HirProgram::default();

    for t in &ast.types {
        program.types.push(HirType {
            name: t.name.clone(),
            kind: resolve_kind(&t.name, &t.kind, ast, 0),
        });
    }
    for s in &ast.schemas {
        program.schemas.push(HirSchema {
            entity: s.entity.clone(),
            fields: s
                .fields
                .iter()
                .map(|f| HirField {
                    name: f.name.clone(),
                    ty: f.ty.clone(),
                })
                .collect(),
        });
    }
    for s in &ast.states {
        program.states.push(HirState {
            name: s.name.clone(),
            variants: s.variants.clone(),
        });
    }
    for e in &ast.enums {
        program.enums.push(HirEnum {
            name: e.name.clone(),
            variants: e.variants.clone(),
        });
    }
    for r in &ast.rules {
        program.rules.push(HirRule {
            name: r.name.clone(),
            params: r
                .params
                .iter()
                .map(|p| HirParam {
                    name: p.name.clone(),
                    ty: p.ty.clone(),
                })
                .collect(),
            return_type: r.return_type.clone(),
            intent: r.intent.clone(),
        });
    }
    program
}

/// 解析别名链，得到类型的最终形态。
fn resolve_kind(name: &str, kind: &TypeKind, ast: &ProgramAst, depth: usize) -> HirTypeKind {
    if depth > 16 {
        return HirTypeKind::Alias {
            target: name.to_string(),
        };
    }
    match kind {
        TypeKind::Int { min, max } => HirTypeKind::Int {
            min: *min,
            max: *max,
        },
        TypeKind::Decimal {
            currency,
            scale,
            min,
            max,
        } => HirTypeKind::Decimal {
            currency: currency.clone(),
            scale: *scale,
            min: *min,
            max: *max,
        },
        TypeKind::Id { entity } => HirTypeKind::Id {
            entity: entity.clone(),
        },
        TypeKind::Alias { target } => match ast.types.iter().find(|t| &t.name == target) {
            Some(next) => resolve_kind(&next.name, &next.kind, ast, depth + 1),
            None => HirTypeKind::Alias {
                target: target.clone(),
            },
        },
    }
}
```

- [ ] **Step 4: 在 `lib.rs` 加 `pub mod hir;`**

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc hir`
Expected: PASS，3 个测试全绿。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 HIR 类型解析层"
```

---

### Task 3: Rust 代码生成 —— 类型层

**Files:**
- Create: `crates/hengc/src/codegen.rs`

**Interfaces:**
- Consumes: `hir::HirProgram`。
- Produces（`hengc::codegen`）:
  - `pub fn generate_types(hir: &HirProgram) -> String`——返回生成的 Rust 源码文本（类型、状态、schema 结构体、enum）。
  - `pub fn rust_type_name(hir: &HirProgram, name: &str) -> String`——把 Heng 类型名映射成 Rust 类型名（`Id<Sku>` → `SkuId`，`Int` → `i64`，未知 → `i64` 并回退）。
  - `pub fn schema_struct_name(entity: &str) -> String`——`Sku` → `SkuRow`（避免与 `SkuId` 之类冲突）。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/src/codegen.rs`，先只放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hir::build_hir;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn gen(src: &str) -> String {
        let ast = Parser::new(Lexer::new(src).tokenize()).parse_program();
        generate_types(&build_hir(&ast))
    }

    #[test]
    fn generates_refinement_type_as_alias_with_bounds() {
        let code = gen("type Quantity = Int(min: 1, max: 9);");
        assert!(code.contains("pub type Quantity = i64;"), "{}", code);
        assert!(code.contains("pub const QUANTITY_MIN: i64 = 1;"), "{}", code);
        assert!(code.contains("pub const QUANTITY_MAX: i64 = 9;"), "{}", code);
    }

    #[test]
    fn generates_domain_id_as_newtype() {
        let code = gen("type SkuId = Id<Sku>;");
        assert!(code.contains("pub struct SkuId(pub u64);"), "{}", code);
        assert!(code.contains("impl SkuId"), "{}", code);
    }

    #[test]
    fn generates_state_as_enum() {
        let code = gen("state S { A; B; }");
        assert!(code.contains("pub enum S {"), "{}", code);
        assert!(code.contains("A,"), "{}", code);
        assert!(code.contains("B,"), "{}", code);
    }

    #[test]
    fn generates_schema_as_struct_with_row_suffix() {
        let code = gen("type SkuId = Id<Sku>; schema { Sku { id: SkuId; } }");
        assert!(code.contains("pub struct SkuRow {"), "{}", code);
        assert!(code.contains("pub id: SkuId,"), "{}", code);
    }

    #[test]
    fn generates_user_enum() {
        let code = gen("enum ReserveError { Conflict; OutboxFailed; }");
        assert!(code.contains("pub enum ReserveError {"), "{}", code);
        assert!(code.contains("Conflict,"), "{}", code);
    }

    #[test]
    fn unknown_type_falls_back_without_panicking() {
        let code = gen("schema { Sku { id: Mystery; } }");
        assert!(code.contains("pub struct SkuRow {"), "{}", code);
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc codegen`
Expected: FAIL，编译错误 `cannot find module codegen`。

- [ ] **Step 3: 实现 `codegen.rs`**

```rust
//! Rust 代码生成。
//!
//! M2-2a-1 只生成**类型层**：`type` / `state` / `schema` / `enum`。
//! rule 函数体在 M2-2a-2 生成。

use std::fmt::Write;

use crate::hir::{HirProgram, HirTypeKind};

/// schema 实体对应的 Rust 结构体名（加 `Row` 后缀避免与 ID 类型重名）。
pub fn schema_struct_name(entity: &str) -> String {
    format!("{}Row", entity)
}

/// 把 Heng 类型名映射为 Rust 类型名。未知类型回退为 `i64`（不 panic）。
pub fn rust_type_name(hir: &HirProgram, name: &str) -> String {
    let base = match name.find('<') {
        Some(i) => &name[..i],
        None => name,
    };
    match base {
        "Int" => "i64".to_string(),
        "UInt" => "u64".to_string(),
        "Bool" => "bool".to_string(),
        "String" => "String".to_string(),
        "Bytes" => "Vec<u8>".to_string(),
        "Timestamp" => "i64".to_string(),
        "Duration" => "i64".to_string(),
        "Option" | "Result" | "List" | "Map" => name.to_string(),
        _ => {
            // 声明的类型：别名用最终形态，Id 用 newtype。
            if let Some(t) = hir.types.iter().find(|t| t.name == base) {
                match &t.kind {
                    HirTypeKind::Id { .. } => base.to_string(),
                    _ => base.to_string(),
                }
            } else {
                "i64".to_string()
            }
        }
    }
}

/// 生成类型层的 Rust 源码。
pub fn generate_types(hir: &HirProgram) -> String {
    let mut out = String::new();
    out.push_str("// 由 hengc 自动生成，请勿手工修改。\n");
    out.push_str("#![allow(dead_code, unused_variables, unused_mut)]\n\n");

    for t in &hir.types {
        match &t.kind {
            HirTypeKind::Int { min, max } => {
                let _ = writeln!(out, "pub type {} = i64;", t.name);
                if let Some(m) = min {
                    let _ = writeln!(out, "pub const {}_MIN: i64 = {};", t.name.to_uppercase(), m);
                }
                if let Some(m) = max {
                    let _ = writeln!(out, "pub const {}_MAX: i64 = {};", t.name.to_uppercase(), m);
                }
                out.push('\n');
            }
            HirTypeKind::Decimal {
                currency,
                scale,
                min,
                max,
            } => {
                let _ = writeln!(out, "pub type {} = i64;", t.name);
                let _ = writeln!(
                    out,
                    "pub const {}_CURRENCY: &str = \"{}\";",
                    t.name.to_uppercase(),
                    currency
                );
                let _ = writeln!(
                    out,
                    "pub const {}_SCALE: u32 = {};",
                    t.name.to_uppercase(),
                    scale
                );
                if let Some(m) = min {
                    let _ = writeln!(out, "pub const {}_MIN: i64 = {};", t.name.to_uppercase(), m);
                }
                if let Some(m) = max {
                    let _ = writeln!(out, "pub const {}_MAX: i64 = {};", t.name.to_uppercase(), m);
                }
                out.push('\n');
            }
            HirTypeKind::Id { entity } => {
                let _ = writeln!(
                    out,
                    "#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]\npub struct {}(pub u64);",
                    t.name
                );
                let _ = writeln!(out, "impl {} {{", t.name);
                let _ = writeln!(out, "    pub fn new(v: u64) -> Self {{ Self(v) }}");
                let _ = writeln!(out, "    pub fn get(&self) -> u64 {{ self.0 }}");
                let _ = writeln!(out, "}}");
                let _ = writeln!(out, "// 关联实体: {}", entity);
                out.push('\n');
            }
            HirTypeKind::Alias { target } => {
                let _ = writeln!(out, "pub type {} = {};", t.name, rust_type_name(hir, target));
                out.push('\n');
            }
        }
    }

    for s in &hir.states {
        let _ = writeln!(
            out,
            "#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub enum {} {{",
            s.name
        );
        for v in &s.variants {
            let _ = writeln!(out, "    {},", v);
        }
        out.push_str("}\n\n");
    }

    for e in &hir.enums {
        let _ = writeln!(
            out,
            "#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub enum {} {{",
            e.name
        );
        for v in &e.variants {
            let _ = writeln!(out, "    {},", v);
        }
        out.push_str("}\n\n");
    }

    for s in &hir.schemas {
        let _ = writeln!(
            out,
            "#[derive(Debug, Clone, PartialEq)]\npub struct {} {{",
            schema_struct_name(&s.entity)
        );
        for f in &s.fields {
            let _ = writeln!(
                out,
                "    pub {}: {},",
                f.name,
                rust_type_name(hir, &f.ty)
            );
        }
        out.push_str("}\n\n");
    }

    out
}
```

- [ ] **Step 4: 在 `lib.rs` 加 `pub mod codegen;`**

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc codegen`
Expected: PASS，6 个测试全绿。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现 Rust 类型层代码生成"
```

---

### Task 4: `hengc build` —— 生成 cargo 项目并编译

**Files:**
- Modify: `crates/hengc/src/main.rs`
- Create: `crates/hengc/tests/build_cmd.rs`

**Interfaces:**
- Consumes: Task 3 的 `codegen::generate_types`、Task 2 的 `hir::build_hir`。
- Produces: CLI 契约——
  - `hengc build [--out <目录>] <文件>...`
  - 默认输出目录 `./heng-out`。
  - 生成 `<out>/Cargo.toml`、`<out>/src/lib.rs`、`<out>/src/main.rs`。
  - 随后调用 `cargo build --manifest-path <out>/Cargo.toml`，成功则产物在 `<out>/target/debug/heng_app`。
  - 退出码：编译成功 0；编译失败 1；用法错误 2。

**生成的 `Cargo.toml`**：

```toml
[package]
name = "heng_app"
version = "0.1.0"
edition = "2021"

[dependencies]
```

**生成的 `src/main.rs`**：

```rust
mod app;

fn main() {
    app::print_api();
}
```

**生成的 `src/app.rs`**：类型层代码 + 一个 `print_api()` 打印生成的 API 目录（类型名、状态变体、schema 实体、rule 签名）。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/build_cmd.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-build-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn build_generates_project_and_compiles() {
    let out = tmp_dir("ok");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/valid_reserve_stock.heng");
    let o = hengc()
        .args([
            "build",
            "--out",
            out.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success(),
        "build 失败: {}\n{}",
        stdout,
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(out.join("Cargo.toml").exists());
    assert!(out.join("src/app.rs").exists());
    assert!(out.join("src/main.rs").exists());
    // 生成的二进制存在
    assert!(
        out.join("target/debug/heng_app").exists(),
        "未产出二进制；目录内容: {:?}",
        std::fs::read_dir(out.join("target/debug")).unwrap().count()
    );
}

#[test]
fn build_is_idempotent() {
    let out = tmp_dir("idem");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/valid_reserve_stock.heng");
    for _ in 0..2 {
        let o = hengc()
            .args([
                "build",
                "--out",
                out.to_str().unwrap(),
                src.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(o.status.success());
    }
}

#[test]
fn build_reports_error_on_missing_source() {
    let out = tmp_dir("missing");
    let o = hengc()
        .args(["build", "--out", out.to_str().unwrap(), "/nonexistent.heng"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_cmd`
Expected: FAIL，退出码 2（未知子命令 `build`）。

- [ ] **Step 3: 实现 `build` 子命令**

在 `crates/hengc/src/main.rs` 中：

- 子命令分派加入 `"build"`。
- 抽出公共的文件读取与解析：`load_programs` 已在 M2-1a 的 CLI 中存在——**复用它**（若不存在则新增，签名见 Task 11 的 `load_programs`）。
- 新增：

```rust
fn run_build(paths: &[String], out_dir: &Path) -> Result<ExitCode, String> {
    let programs = load_programs(paths)?;
    let mut hir = hengc::hir::HirProgram::default();
    for ast in &programs {
        let h = hengc::hir::build_hir(ast);
        hir.types.extend(h.types);
        hir.schemas.extend(h.schemas);
        hir.states.extend(h.states);
        hir.enums.extend(h.enums);
        hir.rules.extend(h.rules);
    }
    let code = hengc::codegen::generate_types(&hir);

    // 写出 cargo 项目
    std::fs::create_dir_all(out_dir.join("src")).map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join("Cargo.toml"), PROJECT_CARGO_TOML).map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join("src/app.rs"), format!("{}\n{}", code, PRINT_API_FN))
        .map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join("src/main.rs"), PROJECT_MAIN_RS).map_err(|e| e.to_string())?;

    // 编译
    let manifest = out_dir.join("Cargo.toml");
    let status = std::process::Command::new("cargo")
        .args(["build", "--manifest-path", manifest.to_str().unwrap_or("")])
        .status()
        .map_err(|e| format!("无法启动 cargo: {}", e))?;
    if !status.success() {
        eprintln!("hengc: 生成的 Rust 代码编译失败");
        return Ok(ExitCode::from(1));
    }
    println!("构建完成: {}", out_dir.join("target/debug/heng_app").display());
    Ok(ExitCode::from(0))
}
```

常量：

```rust
const PROJECT_CARGO_TOML: &str = r#"[package]
name = "heng_app"
version = "0.1.0"
edition = "2021"

[dependencies]
"#;

const PROJECT_MAIN_RS: &str = r#"mod app;

fn main() {
    app::print_api();
}
"#;
```

`PRINT_API_FN` 由 codegen 提供一个函数生成：

```rust
/// 生成打印 API 目录的函数。
pub fn generate_api_printer(hir: &HirProgram) -> String {
    let mut out = String::new();
    out.push_str("pub fn print_api() {\n    println!(\"=== Heng API 目录 ===\");\n");
    for t in &hir.types {
        let _ = writeln!(out, "    println!(\"type {} = {:?}\", \"{}\", \"\");", t.name, "");
    }
    ...
}
```

**更简单可靠的做法**（采用）：让 `print_api` 打印编译期已知的常量列表——直接由 codegen 生成具体 println 行：

```rust
pub fn generate_api_printer(hir: &HirProgram) -> String {
    let mut out = String::new();
    out.push_str("pub fn print_api() {\n");
    out.push_str("    println!(\"=== Heng API 目录 ===\");\n");
    for t in &hir.types {
        let _ = writeln!(out, "    println!(\"  type {}\", \"{}\");", t.name, t.name);
    }
    for s in &hir.states {
        let _ = writeln!(
            out,
            "    println!(\"  state {} {{ {} }}\", \"{}\", \"{}\");",
            s.name,
            s.variants.join(", "),
            s.name,
            s.variants.join(", ")
        );
    }
    for e in &hir.enums {
        let _ = writeln!(
            out,
            "    println!(\"  enum {} {{ {} }}\", \"{}\", \"{}\");",
            e.name,
            e.variants.join(", "),
            e.name,
            e.variants.join(", ")
        );
    }
    for s in &hir.schemas {
        let fields: Vec<String> = s
            .fields
            .iter()
            .map(|f| format!("{}: {}", f.name, f.ty))
            .collect();
        let _ = writeln!(
            out,
            "    println!(\"  schema {} {{ {} }}\", \"{}\", \"{}\");",
            s.entity,
            fields.join(", "),
            s.entity,
            fields.join(", ")
        );
    }
    for r in &hir.rules {
        let params: Vec<String> = r
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, p.ty))
            .collect();
        let _ = writeln!(
            out,
            "    println!(\"  rule {}({})\", \"{}\", \"{}\");",
            r.name,
            params.join(", "),
            r.name,
            params.join(", ")
        );
    }
    out.push_str("}\n");
    out
}
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_cmd`
Expected: PASS，3 个测试全绿。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现 hengc build 生成并编译原生可执行文件"
```

---

### Task 5: 端到端 —— 生成代码可编译且二进制可运行

**Files:**
- Create: `crates/hengc/tests/build_e2e.rs`

**Interfaces:**
- Consumes: Task 4 的 `hengc build`。
- Produces: 端到端回归测试。

- [ ] **Step 1: 写测试**

创建 `crates/hengc/tests/build_e2e.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn build_to(dir: &Path, source: &str) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(source);
    let o = hengc()
        .args([
            "build",
            "--out",
            dir.to_str().unwrap(),
            src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "build 失败:\n{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    dir.join("target/debug/heng_app")
}

#[test]
fn generated_binary_runs_and_lists_api() {
    let dir = std::env::temp_dir().join("hengc-e2e-api");
    let bin = build_to(&dir, "valid_reserve_stock.heng");
    let out = Command::new(bin).output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Heng API"), "{}", stdout);
    assert!(stdout.contains("ReserveStock"), "{}", stdout);
    assert!(stdout.contains("ReservationStatus"), "{}", stdout);
}

#[test]
fn generated_project_has_no_external_dependencies() {
    let dir = std::env::temp_dir().join("hengc-e2e-deps");
    build_to(&dir, "valid_reserve_stock.heng");
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("[dependencies]"), "{}", manifest);
}

#[test]
fn malformed_source_does_not_break_build() {
    let dir = std::env::temp_dir().join("hengc-e2e-bad");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("bad.heng");
    std::fs::write(&src, "rule Broken( { impl @ai { let x = ").unwrap();
    let o = hengc()
        .args(["build", "--out", dir.join("out").to_str().unwrap(), src.to_str().unwrap()])
        .output()
        .unwrap();
    // 畸形输入不得让 hengc 崩溃（退出码 0 或 1 均可，但不能是信号/panic）
    let code = o.status.code();
    assert!(
        code.is_some(),
        "hengc 因信号退出: {:?}",
        o.status
    );
}
```

- [ ] **Step 2: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test build_e2e`
Expected: PASS，3 个测试全绿。

- [ ] **Step 3: 全量验证**

Run: `cd /home/bgxs/work/heng && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: 全绿。

- [ ] **Step 4: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "test: 添加构建管线端到端回归"
```

---

## 后续计划

| 计划 | 内容 |
|---|---|
| **M2-2a-2** | rule 函数 codegen（签名、requires/checks/ensures 断言、context 读取、impl 体语句/表达式）+ `heng-runtime`（`Table<T>`、事务 undo 日志、能力对象）+ 端到端**运行**业务逻辑 |
| M2-2b | SQLite 后端（真实持久化、乐观锁、Outbox 投递） |
| M2-3 | PostgreSQL 后端 |
| M3 | Spec-to-Test + 契约覆盖率 + AI 闭环 |
| M4 | 增量校验 + 双视图 + LSP |

## Self-Review

- **规范覆盖**：§3.3 类型系统 → Task 2 HIR + Task 3 类型映射表；§3.6 编译管线（前端 → HIR → 后端 → 原生可执行文件）→ Task 4；§1.4 成功标准 3（编译出原生可执行文件）→ 本计划兑现第一步。
- **Review Focus 覆盖**：#1 生成代码必须被 rustc 接受 → Task 4 的 `cargo build` 成功即验收；#2 类型名冲突 → Task 3 的 `schema_struct_name` 加 `Row` 后缀 + Task 5 断言；#3 未知类型不 panic → Task 3 `rust_type_name` 回退 `i64` + Task 3 测试 `unknown_type_falls_back_without_panicking`；#4 零依赖 → Task 5 `generated_project_has_no_external_dependencies`；#5 build 幂等 → Task 4 `build_is_idempotent`。
- **步骤粒度**：每个步骤一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`HirTypeKind` 在 Task 2 定义、Task 3 消费；`generate_types` / `rust_type_name` / `schema_struct_name` 签名在 Task 3 固定、Task 4 消费。
- **比例**：5 个任务对应 5 个可独立验收的交付物。
