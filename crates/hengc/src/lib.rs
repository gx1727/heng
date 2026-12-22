//! Heng 语言前端：词法、语法、静态检查。

pub mod analysis;
pub mod ast;
pub mod checks;
pub mod codegen;
pub mod coverage;
pub mod diagnostic;
pub mod expr;
pub mod facts;
pub mod hir;
pub mod lexer;
pub mod parser;
pub mod runtime;
pub mod spectest;
pub mod template;
pub mod types;
pub mod view;
