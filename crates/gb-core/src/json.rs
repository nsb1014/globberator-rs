//! Small accessors for loosely typed recipe parameters (mirrors JS `??`).
use serde_json::Value;

pub fn f(v: &Value, key: &str, default: f64) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(default)
}
pub fn fo(v: &Value, key: &str) -> Option<f64> { v.get(key).and_then(Value::as_f64) }
/// JS `x || d`: missing, null, 0 and false fall back.
pub fn f_or(v: &Value, key: &str, default: f64) -> f64 {
    match v.get(key).and_then(Value::as_f64) { Some(x) if x != 0.0 => x, _ => default }
}
pub fn b(v: &Value, key: &str) -> Option<bool> { v.get(key).and_then(Value::as_bool) }
pub fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> { v.get(key).and_then(Value::as_str) }
pub fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[])
}
pub fn nums(v: &Value) -> Vec<f64> {
    v.as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default()
}
pub fn v3(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}
pub fn v3k(v: &Value, key: &str) -> Option<[f64; 3]> { v.get(key).and_then(v3) }
pub fn rows(v: &Value) -> Vec<Vec<f64>> {
    v.as_array().map(|a| a.iter().map(nums).collect()).unwrap_or_default()
}
/// Null-safe object view.
pub fn obj(v: &Value, key: &str) -> Value { v.get(key).cloned().unwrap_or(Value::Null) }
