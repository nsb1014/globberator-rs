//! JSON output in the same shape as the JS tools: integral floats print as
//! integers (JS has one number type), 2-space indentation.
use serde_json::{Number, Value};

pub fn normalize(v: Value) -> Value {
    match v {
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if n.is_f64() && f.fract() == 0.0 && f.abs() < 9.0e15 { return Value::Number(Number::from(f as i64)); }
                if f == 0.0 { return Value::Number(Number::from(0)); }
            }
            Value::Number(n)
        }
        Value::Array(a) => Value::Array(a.into_iter().map(normalize).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, normalize(v))).collect()),
        other => other,
    }
}

pub fn pretty(v: &Value) -> String { serde_json::to_string_pretty(&normalize(v.clone())).unwrap() }

/// JS `Number(x.toPrecision(10))`.
pub fn to_precision(x: f64, digits: usize) -> f64 {
    if x == 0.0 || !x.is_finite() { return x; }
    format!("{:.*e}", digits - 1, x).parse().unwrap()
}
