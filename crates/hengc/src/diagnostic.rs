//! 诊断模型与诊断码唯一真源。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Error,
    Warn,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warn => "warn",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub rule: String,
    pub line: usize,
    pub message: String,
}

impl Diagnostic {
    pub fn new(
        code: &'static str,
        severity: Severity,
        rule: impl Into<String>,
        line: usize,
        message: impl Into<String>,
    ) -> Self {
        Diagnostic {
            code,
            severity,
            rule: rule.into(),
            line,
            message: message.into(),
        }
    }

    pub fn error(
        code: &'static str,
        rule: impl Into<String>,
        line: usize,
        message: impl Into<String>,
    ) -> Self {
        Self::new(code, Severity::Error, rule, line, message)
    }

    pub fn warn(
        code: &'static str,
        rule: impl Into<String>,
        line: usize,
        message: impl Into<String>,
    ) -> Self {
        Self::new(code, Severity::Warn, rule, line, message)
    }
}

/// 全部诊断码的唯一真源。禁止在其他文件硬编码诊断码字符串。
pub mod codes {
    pub const E101_INVALID_TRANSITION: &str = "E101_INVALID_TRANSITION";
    pub const W102_MISSING_CONCURRENCY_GUARD: &str = "W102_MISSING_CONCURRENCY_GUARD";
    pub const W103_MISSING_ENSURES: &str = "W103_MISSING_ENSURES";
    pub const W104_REQUIRES_REDUNDANT: &str = "W104_REQUIRES_REDUNDANT";
    pub const E201_UNDECLARED_EFFECT: &str = "E201_UNDECLARED_EFFECT";
    pub const E202_EFFECT_SCOPE_EXCEEDED: &str = "E202_EFFECT_SCOPE_EXCEEDED";
    pub const E301_UNSAFE_TRANSACTION_EXIT: &str = "E301_UNSAFE_TRANSACTION_EXIT";
    pub const E401_CONTRACT_UNVERIFIABLE: &str = "E401_CONTRACT_UNVERIFIABLE";
    pub const E402_CONTEXT_SIDE_EFFECT: &str = "E402_CONTEXT_SIDE_EFFECT";
    pub const E403_IDEMPOTENCY_ORDER: &str = "E403_IDEMPOTENCY_ORDER";
    pub const E404_REQUIRES_UNSATISFIABLE: &str = "E404_REQUIRES_UNSATISFIABLE";
    pub const E405_AFTER_SNAPSHOT_MISSING: &str = "E405_AFTER_SNAPSHOT_MISSING";
    pub const E501_TYPE_MISMATCH: &str = "E501_TYPE_MISMATCH";
    pub const E502_REFINEMENT_VIOLATION: &str = "E502_REFINEMENT_VIOLATION";
    pub const E503_UNDECLARED_NAME: &str = "E503_UNDECLARED_NAME";
    pub const E601_PROJECT_INVALID: &str = "E601_PROJECT_INVALID";
    pub const E602_INVALID_ROUTE: &str = "E602_INVALID_ROUTE";
    pub const E603_PARAM_BINDING_INVALID: &str = "E603_PARAM_BINDING_INVALID";
    pub const E604_UNKNOWN_RULE: &str = "E604_UNKNOWN_RULE";
    pub const E605_DUPLICATE_ROUTE: &str = "E605_DUPLICATE_ROUTE";
    pub const E606_RULE_ROUTED_TWICE: &str = "E606_RULE_ROUTED_TWICE";
    pub const E607_ERROR_VARIANT_UNMAPPED: &str = "E607_ERROR_VARIANT_UNMAPPED";
    pub const E608_INVALID_STATUS: &str = "E608_INVALID_STATUS";
    pub const E609_ERROR_MAPPING_ON_NON_RESULT: &str = "E609_ERROR_MAPPING_ON_NON_RESULT";
    pub const E610_PARAM_TYPE_NOT_BINDABLE: &str = "E610_PARAM_TYPE_NOT_BINDABLE";
    pub const W110_SERVICE_ENTRY_IS_DEMO: &str = "W110_SERVICE_ENTRY_IS_DEMO";
    pub const E701_IMPURE_FUNCTION: &str = "E701_IMPURE_FUNCTION";
    pub const E702_FUNCTION_CALLS_RULE: &str = "E702_FUNCTION_CALLS_RULE";
    pub const E703_FUNCTION_HAS_EFFECTS: &str = "E703_FUNCTION_HAS_EFFECTS";
    pub const E704_LOOP_CONTROL_OUTSIDE_LOOP: &str = "E704_LOOP_CONTROL_OUTSIDE_LOOP";
    pub const E801_UNKNOWN_MODULE: &str = "E801_UNKNOWN_MODULE";
    pub const E802_PRIVATE_ACCESS: &str = "E802_PRIVATE_ACCESS";
    pub const E803_MISSING_IMPORT: &str = "E803_MISSING_IMPORT";
    pub const E804_IMPORT_CONFLICT: &str = "E804_IMPORT_CONFLICT";
    pub const E805_DUPLICATE_MODULE: &str = "E805_DUPLICATE_MODULE";
    pub const W120_UNUSED_IMPORT: &str = "W120_UNUSED_IMPORT";
    pub const E806_UNKNOWN_QUALIFIER: &str = "E806_UNKNOWN_QUALIFIER";
}

pub const ALL_CODES: [&str; 37] = [
    codes::E101_INVALID_TRANSITION,
    codes::W102_MISSING_CONCURRENCY_GUARD,
    codes::W103_MISSING_ENSURES,
    codes::W104_REQUIRES_REDUNDANT,
    codes::E201_UNDECLARED_EFFECT,
    codes::E202_EFFECT_SCOPE_EXCEEDED,
    codes::E301_UNSAFE_TRANSACTION_EXIT,
    codes::E401_CONTRACT_UNVERIFIABLE,
    codes::E402_CONTEXT_SIDE_EFFECT,
    codes::E403_IDEMPOTENCY_ORDER,
    codes::E404_REQUIRES_UNSATISFIABLE,
    codes::E405_AFTER_SNAPSHOT_MISSING,
    codes::E501_TYPE_MISMATCH,
    codes::E502_REFINEMENT_VIOLATION,
    codes::E503_UNDECLARED_NAME,
    codes::E601_PROJECT_INVALID,
    codes::E602_INVALID_ROUTE,
    codes::E603_PARAM_BINDING_INVALID,
    codes::E604_UNKNOWN_RULE,
    codes::E605_DUPLICATE_ROUTE,
    codes::E606_RULE_ROUTED_TWICE,
    codes::E607_ERROR_VARIANT_UNMAPPED,
    codes::E608_INVALID_STATUS,
    codes::E609_ERROR_MAPPING_ON_NON_RESULT,
    codes::E610_PARAM_TYPE_NOT_BINDABLE,
    codes::W110_SERVICE_ENTRY_IS_DEMO,
    codes::E701_IMPURE_FUNCTION,
    codes::E702_FUNCTION_CALLS_RULE,
    codes::E703_FUNCTION_HAS_EFFECTS,
    codes::E704_LOOP_CONTROL_OUTSIDE_LOOP,
    codes::E801_UNKNOWN_MODULE,
    codes::E802_PRIVATE_ACCESS,
    codes::E803_MISSING_IMPORT,
    codes::E804_IMPORT_CONFLICT,
    codes::E805_DUPLICATE_MODULE,
    codes::W120_UNUSED_IMPORT,
    codes::E806_UNKNOWN_QUALIFIER,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_as_str_is_stable() {
        assert_eq!(Severity::Error.as_str(), "error");
        assert_eq!(Severity::Warn.as_str(), "warn");
    }

    #[test]
    fn diagnostic_error_constructor_sets_fields() {
        let d = Diagnostic::error(
            codes::E101_INVALID_TRANSITION,
            "ReserveStock",
            42,
            "目标状态非法",
        );
        assert_eq!(d.code, "E101_INVALID_TRANSITION");
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.rule, "ReserveStock");
        assert_eq!(d.line, 42);
        assert_eq!(d.message, "目标状态非法");
    }

    #[test]
    fn all_codes_has_no_duplicates_and_expected_length() {
        let mut seen = std::collections::HashSet::new();
        for c in ALL_CODES.iter() {
            assert!(seen.insert(*c), "重复诊断码: {}", c);
        }
        assert_eq!(ALL_CODES.len(), 37);
    }
}
