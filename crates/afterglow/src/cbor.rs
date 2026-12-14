//! Deterministic CBOR encode (RFC 8949 §4.2.1) and decode via ciborium.

use std::collections::BTreeMap;

use ciborium::value::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CborError {
    #[error("cbor encode: {0}")]
    Encode(String),
    #[error("cbor decode: {0}")]
    Decode(String),
    #[error("expected CBOR map")]
    NotMap,
}

/// Encode a map with string keys in deterministic (byte-sorted key) order.
pub fn encode_map(entries: &[(&str, Value)]) -> Result<Vec<u8>, CborError> {
    let mut sorted: BTreeMap<Vec<u8>, (String, Value)> = BTreeMap::new();
    for (k, v) in entries {
        let key_cbor = encode_text(k)?;
        sorted.insert(key_cbor, ((*k).to_string(), v.clone()));
    }
    let n = sorted.len();
    let mut out = encode_map_header(n)?;
    for (key_bytes, (_, val)) in sorted {
        out.extend_from_slice(&key_bytes);
        out.extend(encode_value(&val)?);
    }
    Ok(out)
}

pub fn decode_map(bytes: &[u8]) -> Result<BTreeMap<String, Value>, CborError> {
    let value: Value =
        ciborium::de::from_reader(bytes).map_err(|e| CborError::Decode(e.to_string()))?;
    let Value::Map(pairs) = value else {
        return Err(CborError::NotMap);
    };
    let mut map = BTreeMap::new();
    for (k, v) in pairs {
        let Value::Text(s) = k else {
            continue;
        };
        map.insert(s, v);
    }
    Ok(map)
}

pub fn encode_value(v: &Value) -> Result<Vec<u8>, CborError> {
    let mut buf = Vec::new();
    ciborium::ser::into_writer(v, &mut buf).map_err(|e| CborError::Encode(e.to_string()))?;
    // ciborium may not sort map keys; for nested maps we rebuild.
    if let Value::Map(pairs) = v {
        let entries: Vec<(String, Value)> = pairs
            .iter()
            .filter_map(|(k, val)| match k {
                Value::Text(t) => Some((t.clone(), val.clone())),
                _ => None,
            })
            .collect();
        let refs: Vec<(&str, Value)> = entries
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        return encode_map(&refs);
    }
    Ok(buf)
}

fn encode_text(s: &str) -> Result<Vec<u8>, CborError> {
    encode_value(&Value::Text(s.to_string()))
}

fn encode_map_header(n: usize) -> Result<Vec<u8>, CborError> {
    if n <= 23 {
        Ok(vec![0xA0 | (n as u8)])
    } else if n <= 0xFF {
        Ok(vec![0xB8, n as u8])
    } else if n <= 0xFFFF {
        Ok(vec![0xB9, (n >> 8) as u8, (n & 0xFF) as u8])
    } else {
        Err(CborError::Encode("map too large".into()))
    }
}

pub fn get_u64(map: &BTreeMap<String, Value>, key: &str) -> Option<u64> {
    match map.get(key)? {
        Value::Integer(i) => u64::try_from(*i).ok(),
        _ => None,
    }
}

pub fn get_bool(map: &BTreeMap<String, Value>, key: &str) -> Option<bool> {
    match map.get(key)? {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

pub fn get_text(map: &BTreeMap<String, Value>, key: &str) -> Option<String> {
    match map.get(key)? {
        Value::Text(s) => Some(s.clone()),
        _ => None,
    }
}

pub fn get_bytes(map: &BTreeMap<String, Value>, key: &str) -> Option<Vec<u8>> {
    match map.get(key)? {
        Value::Bytes(b) => Some(b.clone()),
        _ => None,
    }
}

pub fn get_text_array(map: &BTreeMap<String, Value>, key: &str) -> Option<Vec<String>> {
    match map.get(key)? {
        Value::Array(arr) => {
            let mut out = Vec::new();
            for v in arr {
                match v {
                    Value::Text(s) => out.push(s.clone()),
                    _ => return None,
                }
            }
            Some(out)
        }
        _ => None,
    }
}

pub fn uint(n: u64) -> Value {
    Value::Integer(n.into())
}

pub fn text(s: impl Into<String>) -> Value {
    Value::Text(s.into())
}

pub fn bytes(b: Vec<u8>) -> Value {
    Value::Bytes(b)
}

pub fn bool_val(b: bool) -> Value {
    Value::Bool(b)
}

pub fn text_array(items: &[String]) -> Value {
    Value::Array(items.iter().map(|s| Value::Text(s.clone())).collect())
}
