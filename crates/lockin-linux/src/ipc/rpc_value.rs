//! Helpers converting between `lockin.ipc.v1.RpcValue` and typed Rust values.

use std::collections::HashMap;

use lockin_proto::ipc::v1::{RpcList, RpcMap, RpcValue, rpc_value};

#[must_use]
pub fn val_bool(v: bool) -> RpcValue {
    RpcValue {
        kind: Some(rpc_value::Kind::BoolValue(v)),
    }
}

#[must_use]
pub fn val_double(v: f64) -> RpcValue {
    RpcValue {
        kind: Some(rpc_value::Kind::DoubleValue(v)),
    }
}

#[must_use]
pub fn val_int(v: i64) -> RpcValue {
    RpcValue {
        kind: Some(rpc_value::Kind::IntValue(v)),
    }
}

#[must_use]
pub fn val_string(v: impl Into<String>) -> RpcValue {
    RpcValue {
        kind: Some(rpc_value::Kind::StringValue(v.into())),
    }
}

#[must_use]
pub fn val_bytes(v: Vec<u8>) -> RpcValue {
    RpcValue {
        kind: Some(rpc_value::Kind::BytesValue(v)),
    }
}

#[must_use]
pub fn val_list(items: Vec<RpcValue>) -> RpcValue {
    RpcValue {
        kind: Some(rpc_value::Kind::ListValue(RpcList { items })),
    }
}

#[must_use]
pub fn val_map(entries: HashMap<String, RpcValue>) -> RpcValue {
    RpcValue {
        kind: Some(rpc_value::Kind::MapValue(RpcMap { entries })),
    }
}

#[must_use]
pub fn val_null() -> RpcValue {
    RpcValue {
        kind: Some(rpc_value::Kind::NullValue(true)),
    }
}

#[must_use]
pub fn arg_str(args: &[RpcValue], idx: usize) -> String {
    match args.get(idx).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::StringValue(s)) => s.clone(),
        _ => String::new(),
    }
}

#[must_use]
pub fn arg_bytes(args: &[RpcValue], idx: usize) -> Vec<u8> {
    match args.get(idx).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::BytesValue(b)) => b.clone(),
        _ => Vec::new(),
    }
}

#[must_use]
pub fn arg_bool(args: &[RpcValue], idx: usize) -> bool {
    match args.get(idx).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::BoolValue(b)) => *b,
        _ => false,
    }
}

#[must_use]
pub fn arg_opt_bool(args: &[RpcValue], idx: usize) -> Option<bool> {
    match args.get(idx).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::BoolValue(b)) => Some(*b),
        _ => None,
    }
}

#[must_use]
pub fn arg_i64(args: &[RpcValue], idx: usize) -> i64 {
    match args.get(idx).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::IntValue(n)) => *n,
        _ => 0,
    }
}

#[must_use]
pub fn arg_i32(args: &[RpcValue], idx: usize) -> i32 {
    i32::try_from(arg_i64(args, idx)).unwrap_or(0)
}

#[must_use]
pub fn arg_u32(args: &[RpcValue], idx: usize) -> u32 {
    u32::try_from(arg_i64(args, idx).max(0)).unwrap_or(0)
}

#[must_use]
pub fn arg_f64(args: &[RpcValue], idx: usize) -> f64 {
    match args.get(idx).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::DoubleValue(f)) => *f,
        Some(rpc_value::Kind::IntValue(n)) => {
            // Precision loss acceptable for small coordinate/limit integers.
            #[allow(clippy::cast_precision_loss)]
            {
                *n as f64
            }
        }
        _ => 0.0,
    }
}

#[must_use]
pub fn arg_str_list(args: &[RpcValue], idx: usize) -> Vec<String> {
    let Some(rpc_value::Kind::ListValue(list)) = args.get(idx).and_then(|v| v.kind.as_ref()) else {
        return Vec::new();
    };
    list.items
        .iter()
        .filter_map(|item| match item.kind.as_ref() {
            Some(rpc_value::Kind::StringValue(s)) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

#[must_use]
pub fn arg_map(args: &[RpcValue], idx: usize) -> Option<&HashMap<String, RpcValue>> {
    match args.get(idx).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::MapValue(m)) => Some(&m.entries),
        _ => None,
    }
}

#[must_use]
pub fn map_str(map: &HashMap<String, RpcValue>, key: &str) -> String {
    match map.get(key).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::StringValue(s)) => s.clone(),
        _ => String::new(),
    }
}

#[must_use]
pub fn map_bytes(map: &HashMap<String, RpcValue>, key: &str) -> Vec<u8> {
    match map.get(key).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::BytesValue(b)) => b.clone(),
        _ => Vec::new(),
    }
}

#[must_use]
pub fn map_bool(map: &HashMap<String, RpcValue>, key: &str) -> bool {
    match map.get(key).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::BoolValue(b)) => *b,
        _ => false,
    }
}

#[must_use]
pub fn map_i64(map: &HashMap<String, RpcValue>, key: &str) -> i64 {
    match map.get(key).and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::IntValue(n)) => *n,
        _ => 0,
    }
}
