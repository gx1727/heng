//! 程序事实的手写二进制编解码（无依赖）。
//!
//! 格式：`HGC1`（4 字节魔数）+ 版本 u32 小端 + 编码体。
//! 任何越界或畸形输入都返回 `None`（调用方丢弃缓存）。

use crate::ast::{CmpOp, Comparison, Operand};
use crate::facts::{
    FieldFact, ParamFact, ProgramFacts, RuleFact, SchemaFact, StateFact, TypeFact, TypeFactKind,
};

const MAGIC: &[u8; 4] = b"HGC1";
const VERSION: u32 = 1;

// ---------- 编码 ----------

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.buf.extend_from_slice(s.as_bytes());
    }
    fn opt_i64(&mut self, v: Option<i64>) {
        match v {
            Some(x) => {
                self.u8(1);
                self.i64(x);
            }
            None => self.u8(0),
        }
    }
    fn comparison(&mut self, c: &Comparison) {
        self.operand(&c.lhs);
        self.cmp_op(c.op);
        self.operand(&c.rhs);
    }
    fn operand(&mut self, o: &Operand) {
        match o {
            Operand::Ident(s) => {
                self.u8(0);
                self.str(s);
            }
            Operand::Literal(n) => {
                self.u8(1);
                self.i64(*n);
            }
            Operand::Unsupported => self.u8(2),
        }
    }
    fn cmp_op(&mut self, op: CmpOp) {
        self.u8(match op {
            CmpOp::Ge => 0,
            CmpOp::Le => 1,
            CmpOp::Gt => 2,
            CmpOp::Lt => 3,
            CmpOp::Eq => 4,
            CmpOp::Ne => 5,
        });
    }
}

/// 编码程序事实。
pub fn encode(f: &ProgramFacts) -> Vec<u8> {
    let mut w = Writer { buf: Vec::new() };
    w.buf.extend_from_slice(MAGIC);
    w.u32(VERSION);

    w.u32(f.types.len() as u32);
    for t in &f.types {
        w.str(&t.name);
        match &t.kind {
            TypeFactKind::Int { min, max } => {
                w.u8(0);
                w.opt_i64(*min);
                w.opt_i64(*max);
            }
            TypeFactKind::Decimal {
                currency,
                scale,
                min,
                max,
            } => {
                w.u8(1);
                w.str(currency);
                w.u32(*scale);
                w.opt_i64(*min);
                w.opt_i64(*max);
            }
            TypeFactKind::Id { entity } => {
                w.u8(2);
                w.str(entity);
            }
            TypeFactKind::Alias { target } => {
                w.u8(3);
                w.str(target);
            }
        }
        w.u32(t.line as u32);
    }

    w.u32(f.states.len() as u32);
    for s in &f.states {
        w.str(&s.name);
        w.u32(s.transitions.len() as u32);
        for (a, b) in &s.transitions {
            w.str(a);
            w.str(b);
        }
    }

    w.u32(f.schemas.len() as u32);
    for s in &f.schemas {
        w.str(&s.entity);
        w.u32(s.fields.len() as u32);
        for fld in &s.fields {
            w.str(&fld.name);
            w.str(&fld.ty);
            w.u32(fld.line as u32);
        }
    }

    w.u32(f.rules.len() as u32);
    for r in &f.rules {
        w.str(&r.name);
        w.u32(r.params.len() as u32);
        for p in &r.params {
            w.str(&p.name);
            w.str(&p.ty);
            w.opt_i64(p.default);
            w.u32(p.line as u32);
        }
        w.u32(r.requires.len() as u32);
        for (text, line, cmp) in &r.requires {
            w.str(text);
            w.u32(*line as u32);
            match cmp {
                Some(c) => {
                    w.u8(1);
                    w.comparison(c);
                }
                None => w.u8(0),
            }
        }
        w.u32(r.context.len() as u32);
        for c in &r.context {
            w.str(c);
        }
        w.u32(r.transitions.len() as u32);
        for (t, line) in &r.transitions {
            w.str(t);
            w.u32(*line as u32);
        }
    }

    w.buf
}

// ---------- 解码 ----------

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
    fn u32(&mut self) -> Option<u32> {
        let bytes: [u8; 4] = self.buf.get(self.pos..self.pos + 4)?.try_into().ok()?;
        self.pos += 4;
        Some(u32::from_le_bytes(bytes))
    }
    fn i64(&mut self) -> Option<i64> {
        let bytes: [u8; 8] = self.buf.get(self.pos..self.pos + 8)?.try_into().ok()?;
        self.pos += 8;
        Some(i64::from_le_bytes(bytes))
    }
    fn str(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        let bytes = self.buf.get(self.pos..self.pos + len)?;
        self.pos += len;
        String::from_utf8(bytes.to_vec()).ok()
    }
    fn opt_i64(&mut self) -> Option<Option<i64>> {
        match self.u8()? {
            0 => Some(None),
            1 => Some(Some(self.i64()?)),
            _ => None,
        }
    }
    fn operand(&mut self) -> Option<Operand> {
        match self.u8()? {
            0 => Some(Operand::Ident(self.str()?)),
            1 => Some(Operand::Literal(self.i64()?)),
            2 => Some(Operand::Unsupported),
            _ => None,
        }
    }
    fn cmp_op(&mut self) -> Option<CmpOp> {
        Some(match self.u8()? {
            0 => CmpOp::Ge,
            1 => CmpOp::Le,
            2 => CmpOp::Gt,
            3 => CmpOp::Lt,
            4 => CmpOp::Eq,
            5 => CmpOp::Ne,
            _ => return None,
        })
    }
    fn comparison(&mut self) -> Option<Comparison> {
        let lhs = self.operand()?;
        let op = self.cmp_op()?;
        let rhs = self.operand()?;
        Some(Comparison { lhs, op, rhs })
    }
}

/// 解码程序事实；畸形或版本不符返回 `None`。
pub fn decode(bytes: &[u8]) -> Option<ProgramFacts> {
    if bytes.len() < 8 || &bytes[..4] != MAGIC {
        return None;
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    if version != VERSION {
        return None;
    }
    let mut r = Reader { buf: bytes, pos: 8 };

    let n = r.u32()? as usize;
    let mut types = Vec::new();
    for _ in 0..n {
        let name = r.str()?;
        let kind = match r.u8()? {
            0 => TypeFactKind::Int {
                min: r.opt_i64()?,
                max: r.opt_i64()?,
            },
            1 => TypeFactKind::Decimal {
                currency: r.str()?,
                scale: r.u32()?,
                min: r.opt_i64()?,
                max: r.opt_i64()?,
            },
            2 => TypeFactKind::Id { entity: r.str()? },
            3 => TypeFactKind::Alias { target: r.str()? },
            _ => return None,
        };
        let line = r.u32()? as usize;
        types.push(TypeFact { name, kind, line });
    }

    let n = r.u32()? as usize;
    let mut states = Vec::new();
    for _ in 0..n {
        let name = r.str()?;
        let m = r.u32()? as usize;
        let mut transitions = Vec::new();
        for _ in 0..m {
            let a = r.str()?;
            let b = r.str()?;
            transitions.push((a, b));
        }
        states.push(StateFact { name, transitions });
    }

    let n = r.u32()? as usize;
    let mut schemas = Vec::new();
    for _ in 0..n {
        let entity = r.str()?;
        let m = r.u32()? as usize;
        let mut fields = Vec::new();
        for _ in 0..m {
            let fname = r.str()?;
            let fty = r.str()?;
            let line = r.u32()? as usize;
            fields.push(FieldFact {
                name: fname,
                ty: fty,
                line,
            });
        }
        schemas.push(SchemaFact { entity, fields });
    }

    let n = r.u32()? as usize;
    let mut rules = Vec::new();
    for _ in 0..n {
        let name = r.str()?;
        let m = r.u32()? as usize;
        let mut params = Vec::new();
        for _ in 0..m {
            let pname = r.str()?;
            let pty = r.str()?;
            let default = r.opt_i64()?;
            let line = r.u32()? as usize;
            params.push(ParamFact {
                name: pname,
                ty: pty,
                default,
                line,
            });
        }
        let m = r.u32()? as usize;
        let mut requires = Vec::new();
        for _ in 0..m {
            let text = r.str()?;
            let line = r.u32()? as usize;
            let cmp = match r.u8()? {
                1 => Some(r.comparison()?),
                _ => None,
            };
            requires.push((text, line, cmp));
        }
        let m = r.u32()? as usize;
        let mut context = Vec::new();
        for _ in 0..m {
            context.push(r.str()?);
        }
        let m = r.u32()? as usize;
        let mut transitions = Vec::new();
        for _ in 0..m {
            let t = r.str()?;
            let line = r.u32()? as usize;
            transitions.push((t, line));
        }
        rules.push(RuleFact {
            name,
            params,
            requires,
            context,
            transitions,
        });
    }

    Some(ProgramFacts {
        types,
        states,
        schemas,
        rules,
    })
}
