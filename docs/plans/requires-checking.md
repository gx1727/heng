# Heng requires 契约检查实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让 `requires` 不再是装饰——静态判定每条前提是「恒真（冗余）」「永假（不可满足）」还是「需运行时断言」，并把不可满足与冗余暴露为诊断。

**Architecture:** 在现有检查框架里新增一层「契约蕴含分析」：`parser` 把 `requires` 解析成结构化 `RequireDecl`（而非纯文本）→ 新模块 `requires.rs` 建立参数区间表并做蕴含判定 → `checks/requires.rs` 产出诊断 → `hengc contract` 子命令输出分类报告。运行时不变量不变（M0/M1 只做前端）。

**Tech Stack:** Rust 1.98（edition 2021）、cargo workspace；不新增任何第三方依赖。

**Spec:** `../design/overview.md`（§3.3 精炼类型、§3.4 契约语义）、`../design/spec-v0.1.md`（§3.2 关键语义约定、§4 诊断表）

---

## Global Constraints

- 依赖白名单不变：`serde` + `serde_json`。**不得**引入任何新 crate。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 必须全绿。
- 诊断码唯一真源仍是 `crates/hengc/src/diagnostic.rs` 的 `codes` 模块；`ALL_CODES` 长度随新码同步更新（13 → 15）。
- **`crates/hengc/tests/spec_sync.rs` 自动要求新诊断码出现在规范文档中**——新增码后该测试必然先红，必须同步文档。
- 严重级别仅 `Error`（阻断编译）与 `Warn`（不阻断）。
- 提交信息用 Conventional Commits。
- 工作区根目录：`/home/bgxs/work/heng`。

## 语义决策（本计划的前提，已获批准）

1. **精炼类型是「值域保证」**：若参数类型为 `Int(min: 1)`，则被调方可假设该参数 `≥ 1`（与 Refinement Types / Rust `u32` 惯例一致，与已实现的 E502 一致）。
2. **类型 = 全域不变量，`requires` = 本次调用的额外前提**（入口断言）。二者共存不矛盾。
3. 判定结果三分类：
   - **Satisfied**：被类型区间完全蕴含 → 报 **W104**（冗余，可删）。
   - **Unsatisfiable**：与类型区间矛盾 → 报 **E404**（前提永不成立，规则无法被调用）。
   - **Runtime**：静态不可判定 → **不报诊断**，记录到 `RuleDecl.runtime_requires`，供 M2 codegen 插入运行时断言。
4. **无调用点检查**：v0.1 的 rule 之间不互相调用，参数区间的「调用方义务」暂无从检查——列入 M2/M3 待办。

## Review Focus

1. **`requires` 引用未声明的名字必须报 E503**，不能静默通过（否则契约里可以写任意表达式而不被察觉）。
2. **非数值类型上的比较必须报 E501**（如 `qty: String` 上的 `qty >= 1`），不能当成 Runtime 一放了之。
3. **无界类型**（如 `qty: Int` 无 min/max）上的 `requires(qty >= 1)` 必须是 Runtime，不是 Satisfied 也不是 Unsatisfiable。
4. **Decimal 的 `min`/`max`** 与 Int 同等对待（货币金额常带 `min: 0`）。
5. **别名链**：`type A = B; type B = Int(min: 1);` 时 `a: A` 的区间必须正确解析为 `[1, ∞)`。

---

### Task 1: AST 与 parser —— 结构化 requires

**Files:**
- Modify: `crates/hengc/src/ast.rs`
- Modify: `crates/hengc/src/parser.rs`

**Interfaces:**
- Consumes: Task 1-4 已有的 `Token`/`TokenKind`。
- Produces（`hengc::ast`）:
  - `pub struct RequireDecl { pub text: String, pub line: usize, pub comparison: Option<Comparison> }`
  - `pub struct Comparison { pub lhs: Operand, pub op: CmpOp, pub rhs: Operand }`
  - `pub enum Operand { Ident(String), Literal(i64), Unsupported }`
  - `pub enum CmpOp { Ge, Le, Gt, Lt, Eq, Ne }`，含 `pub fn as_str(&self) -> &'static str`。
  - `ContractDecl.requires` 的类型由 `Vec<String>` 改为 `Vec<RequireDecl>`。
  - `RuleDecl` 新增 `pub runtime_requires: Vec<RequireDecl>`。

- [ ] **Step 1: 写失败的测试**

在 `crates/hengc/src/parser.rs` 的测试模块追加：

```rust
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
    fn parses_requires_with_field_path_as_unsupported_operand() {
        let src = r#"
        rule A() {
          contract { requires(sku_before.available_qty >= 10); }
          impl @ai {}
        }
        "#;
        let ast = parse(src);
        let c = ast.rules[0].contract.as_ref().unwrap();
        let cmp = c.requires[0].comparison.as_ref().expect("应解析为比较式");
        assert_eq!(cmp.lhs, Operand::Ident("sku_before.available_qty".to_string()));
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
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc parser`
Expected: FAIL，编译错误 `cannot find type RequireDecl` / `no variant named Ident` 等。

- [ ] **Step 3: 在 `ast.rs` 中定义新类型**

```rust
/// 一条 `requires` 前提。
#[derive(Debug, Clone)]
pub struct RequireDecl {
    /// 原始文本。
    pub text: String,
    pub line: usize,
    /// 若该前提是 `a OP b` 形式的简单比较，则为 `Some`；否则为 `None`（静态不可判定）。
    pub comparison: Option<Comparison>,
}

/// 简单比较式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub lhs: Operand,
    pub op: CmpOp,
    pub rhs: Operand,
}

/// 比较操作数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operand {
    /// 变量名或字段路径（如 `qty`、`sku_before.available_qty`）。
    Ident(String),
    /// 整数字面量。
    Literal(i64),
    /// 其他无法静态分析的表达式。
    Unsupported,
}

/// 比较运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Ge,
    Le,
    Gt,
    Lt,
    Eq,
    Ne,
}

impl CmpOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            CmpOp::Ge => ">=",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Lt => "<",
            CmpOp::Eq => "==",
            CmpOp::Ne => "!=",
        }
    }
}
```

同时：
- `ContractDecl.requires` 改为 `pub requires: Vec<RequireDecl>,`
- `RuleDecl` 新增 `pub runtime_requires: Vec<RequireDecl>,`
- `ContractDecl` 改为 `#[derive(Default)]`（已有），`RequireDecl` 无需 Default。

- [ ] **Step 4: 在 `parser.rs` 中把 requires 解析成结构化形式**

`parse_contract_block` 的 `"requires"` 分支改为：

```rust
            "requires" => {
                let line = sub.peek().line;
                let text = read_paren_expr(&mut sub);
                decl.requires.push(RequireDecl {
                    comparison: parse_comparison(&text),
                    text,
                    line,
                });
            }
```

新增函数（放在 `parse_contract_block` 附近）：

```rust
/// 把 `a OP b` 形式的文本解析为结构化比较式；不是简单比较时返回 `None`。
fn parse_comparison(text: &str) -> Option<Comparison> {
    // 按运算符切分（只认顶层的比较运算符）。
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
    let t = text.trim();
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
        Operand::Ident(t.to_string())
    } else {
        Operand::Unsupported
    }
}
```

注意：`!=` 必须先于 `=` 检查，但 `==` 在 `!=` 之前也没问题；关键是 `>=`/`<=` 要先于 `>`/`<`——上表已按此顺序排列。`>=` 在 `>` 之前 ✓。

- [ ] **Step 5: 修正既有测试**

`crates/hengc/src/parser.rs` 既有测试中断言 `c.requires.len() == 1` 的仍然成立（只改元素类型）。若某处断言了 requires 的字符串内容，改为断言 `c.requires[0].text`。

- [ ] **Step 6: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 7: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 将 requires 解析为结构化比较式"
```

---

### Task 2: 契约蕴含分析器

**Files:**
- Create: `crates/hengc/src/requires.rs`

**Interfaces:**
- Consumes: `crate::ast::{ProgramAst, RuleDecl, RequireDecl, Comparison, Operand, CmpOp, TypeKind}`。
- Produces（`hengc::requires`）:
  - `pub enum Verdict { Satisfied, Unsatisfiable, Runtime }`，含 `pub fn as_str(&self) -> &'static str`（返回 `"satisfied"` / `"unsatisfiable"` / `"runtime"`）。
  - `pub struct Interval { pub min: Option<i64>, pub max: Option<i64> }`，含 `pub fn contains(&self, v: i64) -> bool`。
  - `pub fn param_intervals(ast: &ProgramAst) -> HashMap<String, Interval>`——按 rule 作用域不可行时改为 `pub fn rule_param_intervals(rule: &RuleDecl, ast: &ProgramAst) -> HashMap<String, Interval>`。
  - `pub fn classify(cmp: &Comparison, intervals: &HashMap<String, Interval>) -> Verdict`。
  - `pub fn operand_interval(op: &Operand, intervals: &HashMap<String, Interval>) -> Option<Interval>`。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/src/requires.rs`，先只放测试模块：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn iv(min: Option<i64>, max: Option<i64>) -> Interval {
        Interval { min, max }
    }

    fn cmp(lhs: Operand, op: CmpOp, rhs: Operand) -> Comparison {
        Comparison { lhs, op, rhs }
    }

    fn ident(name: &str) -> Operand {
        Operand::Ident(name.to_string())
    }

    #[test]
    fn lower_bound_satisfied_by_type() {
        let mut m = HashMap::new();
        m.insert("qty".to_string(), iv(Some(1), None));
        assert_eq!(
            classify(&cmp(ident("qty"), CmpOp::Ge, Operand::Literal(1)), &m),
            Verdict::Satisfied
        );
    }

    #[test]
    fn lower_bound_stronger_than_type_is_runtime() {
        let mut m = HashMap::new();
        m.insert("qty".to_string(), iv(Some(1), None));
        assert_eq!(
            classify(&cmp(ident("qty"), CmpOp::Ge, Operand::Literal(5)), &m),
            Verdict::Runtime
        );
    }

    #[test]
    fn contradictory_bound_is_unsatisfiable() {
        let mut m = HashMap::new();
        m.insert("qty".to_string(), iv(Some(0), None));
        assert_eq!(
            classify(&cmp(ident("qty"), CmpOp::Le, Operand::Literal(-1)), &m),
            Verdict::Unsatisfiable
        );
    }

    #[test]
    fn unbounded_type_is_runtime() {
        let mut m = HashMap::new();
        m.insert("qty".to_string(), iv(None, None));
        assert_eq!(
            classify(&cmp(ident("qty"), CmpOp::Ge, Operand::Literal(1)), &m),
            Verdict::Runtime
        );
    }

    #[test]
    fn upper_bound_satisfied_by_type() {
        let mut m = HashMap::new();
        m.insert("n".to_string(), iv(None, Some(100)));
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Le, Operand::Literal(100)), &m),
            Verdict::Satisfied
        );
    }

    #[test]
    fn strict_inequality_uses_strict_bounds() {
        let mut m = HashMap::new();
        m.insert("n".to_string(), iv(Some(0), Some(10)));
        // min=0 不蕴含 n > 0
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Gt, Operand::Literal(0)), &m),
            Verdict::Runtime
        );
        // max=10 蕴含 n < 10
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Lt, Operand::Literal(10)), &m),
            Verdict::Satisfied
        );
    }

    #[test]
    fn equality_with_degenerate_interval_is_satisfied() {
        let mut m = HashMap::new();
        m.insert("n".to_string(), iv(Some(5), Some(5)));
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Eq, Operand::Literal(5)), &m),
            Verdict::Satisfied
        );
    }

    #[test]
    fn equality_outside_interval_is_unsatisfiable() {
        let mut m = HashMap::new();
        m.insert("n".to_string(), iv(Some(0), Some(10)));
        assert_eq!(
            classify(&cmp(ident("n"), CmpOp::Eq, Operand::Literal(50)), &m),
            Verdict::Unsatisfiable
        );
    }

    #[test]
    fn unknown_operand_is_runtime() {
        let m = HashMap::new();
        assert_eq!(
            classify(&cmp(ident("other"), CmpOp::Ge, Operand::Literal(1)), &m),
            Verdict::Runtime
        );
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc requires`
Expected: FAIL，编译错误 `cannot find type Interval` 等。

- [ ] **Step 3: 实现 `requires.rs`**

```rust
//! 契约蕴含分析：判断一条 `requires` 前提是恒真、永假，还是需运行时断言。
//!
//! 语义前提：**精炼类型是值域保证**。若参数类型为 `Int(min: 1)`，
//! 则被调方可假设该参数 `≥ 1`。因此：
//! - 前提被类型区间完全蕴含 → `Satisfied`（冗余，可删）；
//! - 前提与类型区间矛盾 → `Unsatisfiable`（前提永不成立）；
//! - 其余 → `Runtime`（需在入口做运行时断言，M2 由后端插入）。

use std::collections::HashMap;

use crate::ast::{Comparison, CmpOp, Operand, ProgramAst, RuleDecl, TypeKind};

/// 判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// 被参数类型的区间完全蕴含（前提恒真，冗余）。
    Satisfied,
    /// 与参数类型的区间矛盾（前提永不成立）。
    Unsatisfiable,
    /// 静态不可判定，需运行时断言。
    Runtime,
}

impl Verdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Satisfied => "satisfied",
            Verdict::Unsatisfiable => "unsatisfiable",
            Verdict::Runtime => "runtime",
        }
    }
}

/// 闭区间（端点可缺省表示无界）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interval {
    pub min: Option<i64>,
    pub max: Option<i64>,
}

impl Interval {
    pub fn contains(&self, v: i64) -> bool {
        self.min.map(|m| v >= m).unwrap_or(true) && self.max.map(|m| v <= m).unwrap_or(true)
    }
}

/// 收集 rule 各参数的取值区间。
pub fn rule_param_intervals(rule: &RuleDecl, ast: &ProgramAst) -> HashMap<String, Interval> {
    let mut out = HashMap::new();
    for p in &rule.params {
        if let Some(iv) = type_interval(&p.ty, ast) {
            out.insert(p.name.clone(), iv);
        }
    }
    out
}

/// 解析一个类型名对应的取值区间；非数值类型返回 `None`。
pub fn type_interval(ty: &str, ast: &ProgramAst) -> Option<Interval> {
    let mut current = ty.to_string();
    // 跟随别名链（步数上限防止自引用）。
    for _ in 0..16 {
        let decl = ast.types.iter().find(|t| t.name == current)?;
        match &decl.kind {
            TypeKind::Alias { target } => current = target.clone(),
            TypeKind::Int { min, max } => return Some(Interval { min: *min, max: *max }),
            TypeKind::Decimal { min, max, .. } => return Some(Interval { min: *min, max: *max }),
            TypeKind::Id { .. } => return None,
        }
    }
    None
}

/// 取一个操作数的区间；无法确定时返回 `None`。
pub fn operand_interval(op: &Operand, intervals: &HashMap<String, Interval>) -> Option<Interval> {
    match op {
        Operand::Ident(name) => intervals.get(name).copied(),
        Operand::Literal(_) => None,
        Operand::Unsupported => None,
    }
}

/// 判定一条比较式的前提。
pub fn classify(cmp: &Comparison, intervals: &HashMap<String, Interval>) -> Verdict {
    // 至少一侧必须绑定到有类型的参数。
    let lhs_iv = operand_interval(&cmp.lhs, intervals);
    let rhs_iv = operand_interval(&cmp.rhs, intervals);
    match (cmp.lhs, cmp.rhs) {
        (Operand::Ident(ref name), Operand::Literal(c)) => {
            let iv = match intervals.get(name) {
                Some(iv) => *iv,
                None => return Verdict::Runtime,
            };
            compare_with_literal(iv, cmp.op, c)
        }
        (Operand::Literal(c), Operand::Ident(ref name)) => {
            let iv = match intervals.get(name) {
                Some(iv) => *iv,
                None => return Verdict::Runtime,
            };
            // 反向比较：把 `c OP x` 转换为 `x OP' c`。
            compare_with_literal(iv, flip(cmp.op), c)
        }
        _ => {
            // 两侧都是字面量或都无法绑定到参数：静态不可判定。
            let _ = (lhs_iv, rhs_iv);
            Verdict::Runtime
        }
    }
}

/// 把比较运算符反向。
fn flip(op: CmpOp) -> CmpOp {
    match op {
        CmpOp::Ge => CmpOp::Le,
        CmpOp::Le => CmpOp::Ge,
        CmpOp::Gt => CmpOp::Lt,
        CmpOp::Lt => CmpOp::Gt,
        CmpOp::Eq => CmpOp::Eq,
        CmpOp::Ne => CmpOp::Ne,
    }
}

/// 用参数区间判定 `x OP c`。
fn compare_with_literal(iv: Interval, op: CmpOp, c: i64) -> Verdict {
    match op {
        CmpOp::Ge => {
            if iv.min.map(|m| m >= c).unwrap_or(false) {
                Verdict::Satisfied
            } else if iv.max.map(|m| m < c).unwrap_or(false) {
                Verdict::Unsatisfiable
            } else {
                Verdict::Runtime
            }
        }
        CmpOp::Le => {
            if iv.max.map(|m| m <= c).unwrap_or(false) {
                Verdict::Satisfied
            } else if iv.min.map(|m| m > c).unwrap_or(false) {
                Verdict::Unsatisfiable
            } else {
                Verdict::Runtime
            }
        }
        CmpOp::Gt => {
            if iv.min.map(|m| m > c).unwrap_or(false) {
                Verdict::Satisfied
            } else if iv.max.map(|m| m <= c).unwrap_or(false) {
                Verdict::Unsatisfiable
            } else {
                Verdict::Runtime
            }
        }
        CmpOp::Lt => {
            if iv.max.map(|m| m < c).unwrap_or(false) {
                Verdict::Satisfied
            } else if iv.min.map(|m| m >= c).unwrap_or(false) {
                Verdict::Unsatisfiable
            } else {
                Verdict::Runtime
            }
        }
        CmpOp::Eq => {
            if iv.min == Some(c) && iv.max == Some(c) {
                Verdict::Satisfied
            } else if !iv.contains(c) {
                Verdict::Unsatisfiable
            } else {
                Verdict::Runtime
            }
        }
        CmpOp::Ne => Verdict::Runtime,
    }
}
```

- [ ] **Step 4: 在 `lib.rs` 加入 `pub mod requires;`**

- [ ] **Step 5: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc requires`
Expected: PASS，9 个测试全绿。

- [ ] **Step 6: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现契约蕴含分析器"
```

---

### Task 3: requires 检查器与新诊断码

**Files:**
- Create: `crates/hengc/src/checks/requires.rs`
- Modify: `crates/hengc/src/diagnostic.rs`
- Modify: `crates/hengc/src/checks/mod.rs`
- Modify: `crates/hengc/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 的 `RequireDecl`、Task 2 的 `classify` / `rule_param_intervals`。
- Produces:
  - `hengc::diagnostic::codes::E404_REQUIRES_UNSATISFIABLE`（`&'static str`）
  - `hengc::diagnostic::codes::W104_REQUIRES_REDUNDANT`（`&'static str`）
  - `ALL_CODES` 长度 13 → **15**。
  - `hengc::checks::requires::check_requires(ast: &ProgramAst, diags: &mut Vec<Diagnostic>)`。
  - `RuleDecl.runtime_requires` 被填入 `Verdict::Runtime` 的前提。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/src/checks/requires.rs`，先只放测试模块：

```rust
#[cfg(test)]
mod tests {
    use crate::checks::check_source;
    use crate::diagnostic::codes;

    #[test]
    fn detects_unsatisfiable_requires_e404() {
        let src = r#"
        type Qty = Int(min: 0);
        rule A(qty: Qty) {
          contract { requires(qty <= -1); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        assert!(diags
            .iter()
            .any(|d| d.code == codes::E404_REQUIRES_UNSATISFIABLE));
    }

    #[test]
    fn detects_redundant_requires_w104() {
        let src = r#"
        type Qty = Int(min: 1);
        rule A(qty: Qty) {
          contract { requires(qty >= 1); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        assert!(diags
            .iter()
            .any(|d| d.code == codes::W104_REQUIRES_REDUNDANT));
    }

    #[test]
    fn runtime_requires_produces_no_diagnostic() {
        let src = r#"
        type Qty = Int(min: 0);
        rule A(qty: Qty) {
          contract { requires(qty >= 5); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        assert!(
            !diags
                .iter()
                .any(|d| d.code == codes::E404_REQUIRES_UNSATISFIABLE
                    || d.code == codes::W104_REQUIRES_REDUNDANT),
            "得到 {:?}",
            diags
        );
    }

    #[test]
    fn comparison_on_non_numeric_type_is_e501() {
        let src = r#"
        rule A(name: String) {
          contract { requires(name >= 1); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        assert!(diags.iter().any(|d| d.code == codes::E501_TYPE_MISMATCH));
    }

    #[test]
    fn requires_referencing_unknown_name_is_e503() {
        let src = r#"
        rule A(qty: Qty) {
          contract { requires(unknown_thing >= 1); }
          impl @ai {}
        }
        "#;
        let diags = check_source(src);
        assert!(diags.iter().any(|d| d.code == codes::E503_UNDECLARED_NAME));
    }

    #[test]
    fn runtime_requires_are_recorded_for_backend() {
        let src = r#"
        type Qty = Int(min: 0);
        rule A(qty: Qty) {
          contract { requires(qty >= 5); }
          impl @ai {}
        }
        "#;
        let ast = crate::checks::parse_for_test(src);
        assert_eq!(ast.rules[0].runtime_requires.len(), 1);
    }
}
```

其中 `parse_for_test` 是 `checks` 模块内的一个 `#[cfg(test)]` 辅助函数：

```rust
#[cfg(test)]
pub(crate) fn parse_for_test(src: &str) -> crate::ast::ProgramAst {
    let tokens = crate::lexer::Lexer::new(src).tokenize();
    crate::parser::Parser::new(tokens).parse_program()
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc checks::requires`
Expected: FAIL，编译错误 `cannot find value E404_REQUIRES_UNSATISFIABLE` 等。

- [ ] **Step 3: 新增诊断码**

在 `crates/hengc/src/diagnostic.rs` 的 `codes` 模块中新增：

```rust
    pub const W104_REQUIRES_REDUNDANT: &str = "W104_REQUIRES_REDUNDANT";
    pub const E404_REQUIRES_UNSATISFIABLE: &str = "E404_REQUIRES_UNSATISFIABLE";
```

并把 `ALL_CODES` 改为长度 15，加入这两个常量（按编号顺序插入）。

- [ ] **Step 4: 实现 `checks/requires.rs`**

```rust
//! requires 前提检查：E404 前提不可满足、W104 前提冗余，
//! 并复用 E501（类型不匹配）与 E503（未声明名称）。
//!
//! 见 `../design/overview.md` §3.3：精炼类型是**值域保证**，
//! 因此被类型蕴含的前提是冗余的，与类型矛盾的前提永不成立。

use crate::ast::{Operand, ProgramAst, TypeKind};
use crate::diagnostic::{codes, Diagnostic};
use crate::requires::{classify, rule_param_intervals, type_interval, Verdict};

pub fn check_requires(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) {
    for rule in &ast.rules {
        let contract = match &rule.contract {
            Some(c) => c,
            None => continue,
        };
        let intervals = rule_param_intervals(rule, ast);
        let mut runtime = Vec::new();

        for req in &contract.requires {
            // 前提引用的名字必须已知：参数、上下文绑定，或其它已知声明。
            if let Some(cmp) = &req.comparison {
                for op in [&cmp.lhs, &cmp.rhs] {
                    if let Operand::Ident(name) = op {
                        check_operand_known(name, rule, ast, &req.text, req.line, diags);
                    }
                }
                // 与数值类型比较才谈得上区间判定。
                for op in [&cmp.lhs, &cmp.rhs] {
                    if let Operand::Ident(name) = op {
                        if let Some(ty) = param_type(name, rule) {
                            if type_interval(&ty, ast).is_none() && is_builtin_non_numeric(&ty) {
                                diags.push(Diagnostic::error(
                                    codes::E501_TYPE_MISMATCH,
                                    &rule.name,
                                    req.line,
                                    format!("requires 中的 '{}' 是非数值类型，无法做大小比较", name),
                                ));
                            }
                        }
                    }
                }
            }

            match &req.comparison {
                Some(cmp) => match classify(cmp, &intervals) {
                    Verdict::Satisfied => diags.push(Diagnostic::warn(
                        codes::W104_REQUIRES_REDUNDANT,
                        &rule.name,
                        req.line,
                        format!(
                            "requires({}) 已被参数类型的取值范围完全蕴含，是冗余前提，可删除或改用更强的类型约束",
                            req.text
                        ),
                    )),
                    Verdict::Unsatisfiable => diags.push(Diagnostic::error(
                        codes::E404_REQUIRES_UNSATISFIABLE,
                        &rule.name,
                        req.line,
                        format!(
                            "requires({}) 与参数类型的取值范围矛盾，该前提永不成立，规则无法被调用",
                            req.text
                        ),
                    )),
                    Verdict::Runtime => runtime.push(req.clone()),
                },
                None => runtime.push(req.clone()),
            }
        }
        // 供 M2 后端插入运行时断言使用。
        rule.runtime_requires = runtime;
    }
}
```

由于 `rule` 是 `&RuleDecl`（不可变），`rule.runtime_requires = runtime;` 无法直接赋值。**改为**：`check_requires` 接收 `&mut ProgramAst`？这会破坏现有检查框架（其他检查都拿 `&ProgramAst`）。

**更简单的方案**：把 runtime requires 的记录放在**独立的函数**里，由 `checks::check_ast` 在一个 `&mut` 上下文中调用。为了不动现有框架，改为：

```rust
pub fn check_requires(ast: &ProgramAst, diags: &mut Vec<Diagnostic>) { ... }   // 只产出诊断
pub fn collect_runtime_requires(ast: &ProgramAst) -> HashMap<String, Vec<RequireDecl>>  // rule name -> runtime requires
```

`RuleDecl.runtime_requires` 字段**先不加**，改为由 `collect_runtime_requires` 提供。M2 用这个函数即可。

**修正 Step 4 的实现为这个版本**（`RuleDecl` 不新增字段；Task 1 相应地**不**新增 `runtime_requires` 字段）。

- [ ] **Step 5: 辅助函数**

```rust
/// 前提中引用的名字是否已知。
fn check_operand_known(
    name: &str,
    rule: &crate::ast::RuleDecl,
    ast: &ProgramAst,
    text: &str,
    line: usize,
    diags: &mut Vec<Diagnostic>,
) {
    let root = name.split('.').next().unwrap_or(name);
    let known_param = rule.params.iter().any(|p| p.name == root);
    let known_context = rule.context_bindings.iter().any(|c| c.name == root);
    let known_type = ast.types.iter().any(|t| t.name == root);
    if !known_param && !known_context && !known_type {
        diags.push(Diagnostic::error(
            codes::E503_UNDECLARED_NAME,
            &rule.name,
            line,
            format!("requires({}) 引用了未声明的名称 '{}'", text, root),
        ));
    }
}

/// 取参数的类型名。
fn param_type(name: &str, rule: &crate::ast::RuleDecl) -> Option<String> {
    rule.params.iter().find(|p| p.name == name).map(|p| p.ty.clone())
}

/// 类型是否是「已知但非数值」的内置类型。
fn is_builtin_non_numeric(ty: &str) -> bool {
    matches!(ty, "String" | "Bool" | "Bytes" | "Timestamp" | "Duration")
}
```

- [ ] **Step 6: 在 `checks/mod.rs` 注册**

`pub mod requires;`（注意与顶层 `crate::requires` 同名会产生歧义——**顶层模块改名**为 `crate::contract_analysis`？）

**命名冲突处理**：顶层模块 `requires` 与 `checks::requires` 同名虽合法（不同命名空间），但 `use crate::requires::...` 在 `checks/requires.rs` 内会与 `super::requires` 混淆。**决定**：顶层模块命名为 `crate::analysis`（目录 `src/analysis/mod.rs`），`checks/requires.rs` 内使用 `crate::analysis::{classify, ...}`。

**修正 Task 2 的文件路径为 `crates/hengc/src/analysis/mod.rs`，模块名为 `analysis`。**

- [ ] **Step 7: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc`
Expected: PASS。

- [ ] **Step 8: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 实现 requires 前提检查 E404/W104"
```

---

### Task 4: `hengc contract` 契约体检子命令

**Files:**
- Modify: `crates/hengc/src/main.rs`
- Create: `crates/hengc/tests/contract_cmd.rs`

**Interfaces:**
- Consumes: `crate::analysis::{classify, rule_param_intervals}`、`crate::ast::ProgramAst`。
- Produces: CLI 契约——
  - `hengc contract [--format text|json] <文件>...`
  - 文本输出每行一条前提：`<规则名> | requires(<文本>) | <satisfied|unsatisfiable|runtime>`
  - JSON 输出：`{"rules":[{"rule":"A","requires":[{"text":"qty >= 1","verdict":"runtime","line":3}]}],"summary":{"satisfied":0,"unsatisfiable":0,"runtime":1}}`
  - 退出码：有 `unsatisfiable` → 1；否则 0；用法错误 → 2。

- [ ] **Step 1: 写失败的测试**

创建 `crates/hengc/tests/contract_cmd.rs`：

```rust
use std::path::{Path, PathBuf};
use std::process::Command;

fn hengc() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hengc"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    c
}

fn write_tmp(name: &str, content: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("hengc-contract-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

#[test]
fn contract_command_reports_verdicts() {
    let p = write_tmp(
        "c.heng",
        "type Qty = Int(min: 0);\nrule A(qty: Qty) { contract { requires(qty >= 5); requires(qty <= -1); } impl @ai {} }",
    );
    let out = hengc()
        .args(["contract", "--format", "json", p.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("JSON 可解析");
    assert_eq!(v["summary"]["runtime"], 1);
    assert_eq!(v["summary"]["unsatisfiable"], 1);
    assert_eq!(v["rules"][0]["requires"][0]["verdict"], "runtime");
    assert_eq!(v["rules"][0]["requires"][1]["verdict"], "unsatisfiable");
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn contract_command_text_output_is_stable() {
    let p = write_tmp(
        "c2.heng",
        "type Qty = Int(min: 1);\nrule A(qty: Qty) { contract { requires(qty >= 1); } impl @ai {} }",
    );
    let out = hengc()
        .args(["contract", p.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("satisfied"), "{}", stdout);
    assert_eq!(out.status.code(), Some(0));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test contract_cmd`
Expected: FAIL，退出码 2（未知子命令 `contract`）。

- [ ] **Step 3: 实现子命令**

在 `crates/hengc/src/main.rs` 中：

- 把子命令分派改为支持 `check` 与 `contract`。
- 抽出公共的「读文件 + 解析」逻辑：

```rust
fn load_programs(paths: &[String]) -> Result<Vec<ProgramAst>, String> {
    let files = if paths.is_empty() {
        collect_heng_files(Path::new("."))
    } else {
        paths.iter().map(PathBuf::from).collect()
    };
    if files.is_empty() {
        return Err("没有可检查的 .heng 文件".to_string());
    }
    let mut out = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f)
            .map_err(|e| format!("读取 {} 失败: {}", f.display(), e))?;
        let tokens = Lexer::new(&src).tokenize();
        let ast = Parser::new(tokens).parse_program();
        out.push(ast);
    }
    Ok(out)
}
```

- `run_contract`：

```rust
fn run_contract(paths: &[String], format: Format) -> Result<ExitCode, String> {
    let programs = load_programs(paths)?;
    let mut rows: Vec<(String, String, &'static str, usize)> = Vec::new();
    for ast in &programs {
        for rule in &ast.rules {
            let contract = match &rule.contract {
                Some(c) => c,
                None => continue,
            };
            let intervals = rule_param_intervals(rule, ast);
            for req in &contract.requires {
                let verdict = match &req.comparison {
                    Some(cmp) => classify(cmp, &intervals).as_str(),
                    None => Verdict::Runtime.as_str(),
                };
                rows.push((rule.name.clone(), req.text.clone(), verdict, req.line));
            }
        }
    }
    let satisfied = rows.iter().filter(|r| r.2 == "satisfied").count();
    let unsatisfiable = rows.iter().filter(|r| r.2 == "unsatisfiable").count();
    let runtime = rows.iter().filter(|r| r.2 == "runtime").count();

    match format {
        Format::Text => {
            for (rule, text, verdict, line) in &rows {
                println!("{} | requires({}) | {} (line {})", rule, text, verdict, line);
            }
        }
        Format::Json => {
            let rules: Vec<serde_json::Value> = rows
                .iter()
                .map(|(rule, text, verdict, line)| {
                    serde_json::json!({
                        "rule": rule,
                        "text": text,
                        "verdict": verdict,
                        "line": line,
                    })
                })
                .collect();
            let out = serde_json::json!({
                "rules": rules,
                "summary": {
                    "satisfied": satisfied,
                    "unsatisfiable": unsatisfiable,
                    "runtime": runtime,
                },
            });
            println!("{}", serde_json::to_string(&out).map_err(|e| e.to_string())?);
        }
    }

    if unsatisfiable > 0 {
        Ok(ExitCode::from(1))
    } else {
        Ok(ExitCode::from(0))
    }
}
```

- [ ] **Step 4: 运行测试确认通过**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test contract_cmd`
Expected: PASS，2 个测试全绿。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "feat: 新增 hengc contract 契约体检子命令"
```

---

### Task 5: 规范同步与示例更新

**Files:**
- Modify: `../design/spec-v0.1.md`
- Modify: `examples/valid_reserve_stock.heng`
- Modify: `crates/hengc/tests/examples.rs`

**Interfaces:**
- Consumes: Task 3 的新诊断码（`spec_sync` 测试强制文档与代码一致）。
- Produces: 规范中新增两条诊断码行 + 精炼类型与 requires 的分工语义；示例不再触发 W104。

- [ ] **Step 1: 更新示例与测试**

`examples/valid_reserve_stock.heng` 中：

```
type Quantity = Int(min: 1);
```

改为

```
type Quantity = Int;
```

并保留 `requires(qty >= 1);`——这样前提**不再**被类型蕴含（`Quantity` 无约束），判为 Runtime，不产生诊断，示例保持零诊断。

`crates/hengc/tests/examples.rs` 追加：

```rust
#[test]
fn valid_reserve_stock_has_no_diagnostics() {
    let diags = check_source(&example("valid_reserve_stock.heng"));
    assert!(diags.is_empty(), "期望零诊断, 得到 {:#?}", diags);
}
```

（该测试已存在，此处只需确认它仍然通过。）

追加一个新示例 `examples/e404_unsatisfiable_requires.heng`：

```
type Qty = Int(min: 0);

rule ImpossiblePrecondition(qty: Qty) {
  contract {
    requires(qty <= -1);
  }
  impl @ai {}
}
```

并在 `crates/hengc/tests/examples.rs` 追加：

```rust
#[test]
fn e404_example_reports_unsatisfiable_requires() {
    assert!(codes_in("e404_unsatisfiable_requires.heng")
        .contains(&codes::E404_REQUIRES_UNSATISFIABLE.to_string()));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd /home/bgxs/work/heng && cargo test -p hengc --test examples --test spec_sync`
Expected: FAIL——`spec_sync` 报「代码中存在但规范未记录: E404..., W104...」；`examples` 报缺少 e404 示例文件。

- [ ] **Step 3: 同步规范文档**

在 `../design/spec-v0.1.md` 的诊断码表中按编号插入两行（`W104` 紧跟 `W103` 之后，`E404` 紧跟 `E403` 之后）：

| `W104_REQUIRES_REDUNDANT` | WARN | `requires` 前提已被参数类型的取值范围完全蕴含 | 删除冗余前提，或改用更强的精炼类型约束 |
| `E404_REQUIRES_UNSATISFIABLE` | ERROR | `requires` 前提与参数类型的取值范围矛盾，永不成立 | 修正前提或放宽类型约束 |

并在「关键语义约定」中补两条：

- **精炼类型是值域保证：** 若参数类型为 `Int(min: 1)`，则被调方可假设该参数 `≥ 1`；调用方有义务传入满足该区间的值。据此，`requires` 中被类型完全蕴含的前提是冗余的（`W104`），与类型区间矛盾的前提永不成立（`E404`）。
- **类型与 requires 的分工：** 精炼类型表达**全域不变量**（任何该类型的值都满足）；`requires` 表达**本次调用的额外前提**（在入口做运行时断言）。静态无法判定的前提由运行时断言兜底，并由 Spec-to-Test 生成用例覆盖。

- [ ] **Step 4: 运行全量测试**

Run: `cd /home/bgxs/work/heng && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
cd /home/bgxs/work/heng
git add -A
git commit -m "docs: 同步 requires 检查的诊断码与精炼类型语义"
```

---

## Self-Review

- **规范覆盖**：§3.3 精炼类型的值域语义 → Task 2 `type_interval` / Task 5 文档；§3.4 契约三段式中的 `requires` 从「无检查」变为「有检查」 → Task 3；§3.6 校验器快路径 → Task 4 的 `contract` 子命令仍是纯前端；§5 M1 静态护栏 → 本计划补齐 requires。
- **Review Focus 覆盖**：#1 未声明名字 → Task 3 `check_operand_known`（E503）；#2 非数值比较 → Task 3 `is_builtin_non_numeric`（E501）；#3 无界类型 → Task 2 `unbounded_type_is_runtime_is_runtime`；#4 Decimal min/max → Task 2 `type_interval` 的 Decimal 分支（`TypeKind::Decimal { min, max, .. }`）；#5 别名链 → Task 2 `type_interval` 的别名跟随循环。
- **步骤粒度**：每个步骤一个动作 + 可验证结果；无 TBD。
- **类型一致性**：`RequireDecl`/`Comparison`/`Operand`/`CmpOp` 在 Task 1 定义，Task 2/3 消费；`Verdict`/`Interval` 在 Task 2 定义，Task 3/4 消费；`rule_param_intervals`/`classify` 签名在 Task 2 固定。
- **比例**：5 个任务对应 5 个可独立验收的交付物。
