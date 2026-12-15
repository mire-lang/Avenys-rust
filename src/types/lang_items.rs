//! The language items: the skills an operator desugars to.
//!
//! An operator is not a primitive of the language: it is the call of a method
//! of a skill. `a + b` is `Add::add(a, b)`, and the `Add` skill is a language
//! item: the compiler knows it, so a program may implement it for its own
//! types without declaring the skill first.
//!
//! The built-in arithmetic of the primitive types does not go through this
//! path: `1 + 2` is still an integer addition. The desugaring only happens
//! when the left operand is a type that implements the skill of the
//! operator.

/// The skill and the method an operator desugars to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LangItem {
    /// The name of the skill, as it is written in an `impl` block.
    pub skill: &'static str,
    /// The name of the method the skill declares.
    pub method: &'static str,
}

/// The lang item of a binary operator, when the operator has one.
///
/// The comparison operators are not lang items: they answer a `bool` and the
/// built-in comparison already covers every primitive type.
pub fn operator_lang_item(operator: &str) -> Option<LangItem> {
    let (skill, method) = match operator {
        "+" => ("Add", "add"),
        "-" => ("Sub", "sub"),
        "*" => ("Mul", "mul"),
        "/" => ("Div", "div"),
        "%" => ("Rem", "rem"),
        "&" => ("BitAnd", "bitand"),
        "|" => ("BitOr", "bitor"),
        "^" => ("BitXor", "bitxor"),
        "<<" => ("Shl", "shl"),
        ">>" => ("Shr", "shr"),
        _ => return None,
    };
    Some(LangItem { skill, method })
}

/// Every lang item skill, with the method it declares.
///
/// The list is the set of names a program may not redeclare: an `impl` block
/// of one of these skills is the implementation of an operator.
pub const LANG_ITEM_SKILLS: &[(&str, &str)] = &[
    ("Add", "add"),
    ("Sub", "sub"),
    ("Mul", "mul"),
    ("Div", "div"),
    ("Rem", "rem"),
    ("BitAnd", "bitand"),
    ("BitOr", "bitor"),
    ("BitXor", "bitxor"),
    ("Shl", "shl"),
    ("Shr", "shr"),
];

/// The lang item of a skill, when the skill is one.
pub fn skill_lang_item(skill: &str) -> Option<LangItem> {
    LANG_ITEM_SKILLS
        .iter()
        .find(|(name, _)| *name == skill)
        .map(|(name, method)| LangItem {
            skill: name,
            method,
        })
}
