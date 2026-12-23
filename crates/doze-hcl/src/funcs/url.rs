//! doze's own `urlencode`: a value as it is written inside a URL. Go's doze had none. Terraform has one of this name that
//! writes a space as `+` (form encoding), which only a query reads back as a space; here it is `%20`, which every part
//! of a URL reads, because what is put in is mostly a user or a password.

use super::{Spec, str_arg};
use crate::function::{FuncError, Param};
use crate::types::Type;
use crate::value::Value;

pub(super) fn functions() -> Vec<(&'static str, Spec)> {
    vec![(
        "urlencode",
        Spec::new(
            vec![Param::new("str", Type::String)],
            Type::String,
            urlencode,
        ),
    )]
}

/// Each byte that is not one of RFC 3986's unreserved characters as `%41`.
fn urlencode(args: &[Value], _: &Type) -> Result<Value, FuncError> {
    use std::fmt::Write;
    let s = str_arg(args, 0);
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    Ok(Value::string(&out))
}
