//! Afterglow message types (spec §4.3–10).

use std::collections::BTreeMap;

use ciborium::value::Value;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cbor::{
    self, bool_val, bytes, get_bool, get_bytes, get_text, get_text_array, get_u64, text,
    text_array, uint,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MsgType {
    Hello = 0x01,
    HelloAck = 0x02,
    Error = 0x0F,
    RefMap = 0x20,
    RefOpen = 0x21,
    DocBegin = 0x30,
    DocChunk = 0x31,
    DocAck = 0x32,
    DocEnd = 0x33,
    DocCancel = 0x34,
    PanelClear = 0x40,
    ActionReport = 0x41,
}

impl MsgType {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0x01 => Self::Hello,
            0x02 => Self::HelloAck,
            0x0F => Self::Error,
            0x20 => Self::RefMap,
            0x21 => Self::RefOpen,
            0x30 => Self::DocBegin,
            0x31 => Self::DocChunk,
            0x32 => Self::DocAck,
            0x33 => Self::DocEnd,
            0x34 => Self::DocCancel,
            0x40 => Self::PanelClear,
            0x41 => Self::ActionReport,
            _ => return None,
        })
    }
}

#[derive(Debug, Error)]
pub enum MsgError {
    #[error(transparent)]
    Cbor(#[from] cbor::CborError),
    #[error("missing field {0}")]
    Missing(&'static str),
    #[error("invalid field {0}")]
    Invalid(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Hello(Hello),
    HelloAck(HelloAck),
    Error(ErrorMsg),
    RefMap(RefMapMsg),
    RefOpen(RefOpen),
    DocBegin(DocBegin),
    DocChunk(DocChunk),
    DocAck(DocAck),
    DocEnd(DocEnd),
    DocCancel(DocCancel),
    PanelClear(PanelClear),
    ActionReport(ActionReport),
    Unknown { msg_type: u8, critical: bool },
}

impl Message {
    pub fn encode(&self) -> Result<(MsgType, bool, Vec<u8>), MsgError> {
        match self {
            Message::Hello(m) => Ok((MsgType::Hello, false, m.to_cbor()?)),
            Message::HelloAck(m) => Ok((MsgType::HelloAck, false, m.to_cbor()?)),
            Message::Error(m) => Ok((MsgType::Error, false, m.to_cbor()?)),
            Message::RefMap(m) => Ok((MsgType::RefMap, false, m.to_cbor()?)),
            Message::RefOpen(m) => Ok((MsgType::RefOpen, false, m.to_cbor()?)),
            Message::DocBegin(m) => Ok((MsgType::DocBegin, false, m.to_cbor()?)),
            Message::DocChunk(m) => Ok((MsgType::DocChunk, false, m.to_cbor()?)),
            Message::DocAck(m) => Ok((MsgType::DocAck, false, m.to_cbor()?)),
            Message::DocEnd(m) => Ok((MsgType::DocEnd, false, m.to_cbor()?)),
            Message::DocCancel(m) => Ok((MsgType::DocCancel, false, m.to_cbor()?)),
            Message::PanelClear(m) => Ok((MsgType::PanelClear, false, m.to_cbor()?)),
            Message::ActionReport(m) => Ok((MsgType::ActionReport, false, m.to_cbor()?)),
            Message::Unknown { .. } => Err(MsgError::Invalid("cannot encode Unknown")),
        }
    }

    pub fn decode(msg_type: u8, critical: bool, payload: &[u8]) -> Result<Self, MsgError> {
        let Some(ty) = MsgType::from_u8(msg_type) else {
            return Ok(Message::Unknown { msg_type, critical });
        };
        let map = cbor::decode_map(payload)?;
        Ok(match ty {
            MsgType::Hello => Message::Hello(Hello::from_map(&map)?),
            MsgType::HelloAck => Message::HelloAck(HelloAck::from_map(&map)?),
            MsgType::Error => Message::Error(ErrorMsg::from_map(&map)?),
            MsgType::RefMap => Message::RefMap(RefMapMsg::from_map(&map)?),
            MsgType::RefOpen => Message::RefOpen(RefOpen::from_map(&map)?),
            MsgType::DocBegin => Message::DocBegin(DocBegin::from_map(&map)?),
            MsgType::DocChunk => Message::DocChunk(DocChunk::from_map(&map)?),
            MsgType::DocAck => Message::DocAck(DocAck::from_map(&map)?),
            MsgType::DocEnd => Message::DocEnd(DocEnd::from_map(&map)?),
            MsgType::DocCancel => Message::DocCancel(DocCancel::from_map(&map)?),
            MsgType::PanelClear => Message::PanelClear(PanelClear {}),
            MsgType::ActionReport => Message::ActionReport(ActionReport::from_map(&map)?),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub v: u64,
    pub caps: Vec<String>,
    pub chunk: u64,
    pub window: u64,
    pub max_doc: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<bool>,
}

impl Hello {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        let mut entries = vec![
            ("v", uint(self.v)),
            ("caps", text_array(&self.caps)),
            ("chunk", uint(self.chunk)),
            ("window", uint(self.window)),
            ("max_doc", uint(self.max_doc)),
        ];
        if let Some(r) = self.report {
            entries.push(("report", bool_val(r)));
        }
        Ok(cbor::encode_map(&entries)?)
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        Ok(Self {
            v: get_u64(map, "v").ok_or(MsgError::Missing("v"))?,
            caps: get_text_array(map, "caps").ok_or(MsgError::Missing("caps"))?,
            chunk: get_u64(map, "chunk").ok_or(MsgError::Missing("chunk"))?,
            window: get_u64(map, "window").ok_or(MsgError::Missing("window"))?,
            max_doc: get_u64(map, "max_doc").ok_or(MsgError::Missing("max_doc"))?,
            report: get_bool(map, "report"),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelloAck {
    pub caps: Vec<String>,
    pub accept: Vec<String>,
    pub max_doc: u64,
}

impl HelloAck {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        Ok(cbor::encode_map(&[
            ("caps", text_array(&self.caps)),
            ("accept", text_array(&self.accept)),
            ("max_doc", uint(self.max_doc)),
        ])?)
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        Ok(Self {
            caps: get_text_array(map, "caps").ok_or(MsgError::Missing("caps"))?,
            accept: get_text_array(map, "accept").ok_or(MsgError::Missing("accept"))?,
            max_doc: get_u64(map, "max_doc").ok_or(MsgError::Missing("max_doc"))?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorMsg {
    pub code: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub req: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg: Option<String>,
}

impl ErrorMsg {
    pub fn unsupported_critical() -> Self {
        Self {
            code: 1,
            req: None,
            doc: None,
            msg: Some("unsupported message".into()),
        }
    }

    pub fn integrity(doc: u64) -> Self {
        Self {
            code: 10,
            req: None,
            doc: Some(doc),
            msg: Some("checksum mismatch".into()),
        }
    }

    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        let mut e = vec![("code", uint(self.code))];
        if let Some(r) = self.req {
            e.push(("req", uint(r)));
        }
        if let Some(d) = self.doc {
            e.push(("doc", uint(d)));
        }
        if let Some(m) = &self.msg {
            e.push(("msg", text(m.clone())));
        }
        Ok(cbor::encode_map(&e)?)
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        Ok(Self {
            code: get_u64(map, "code").ok_or(MsgError::Missing("code"))?,
            req: get_u64(map, "req"),
            doc: get_u64(map, "doc"),
            msg: get_text(map, "msg"),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegionMsg {
    pub r: u64,
    pub c: u64,
    pub n: u64,
    #[serde(rename = "ref")]
    pub ref_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RefFieldMsg {
    pub r: u64,
    pub c: u64,
    pub n: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RefMapMsg {
    pub seq: u64,
    pub regions: Vec<RegionMsg>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<RefFieldMsg>>,
}

impl RefMapMsg {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        let regions: Vec<Value> = self
            .regions
            .iter()
            .map(|r| {
                let mut e = vec![
                    ("r", uint(r.r)),
                    ("c", uint(r.c)),
                    ("n", uint(r.n)),
                    ("ref", text(r.ref_id.clone())),
                ];
                if let Some(l) = &r.label {
                    e.push(("label", text(l.clone())));
                }
                if let Some(k) = &r.kind {
                    e.push(("kind", text(k.clone())));
                }
                // nested map as Value::Map for encode_value path
                Value::Map(
                    e.into_iter()
                        .map(|(k, v)| (Value::Text(k.into()), v))
                        .collect(),
                )
            })
            .collect();
        let mut entries = vec![("seq", uint(self.seq)), ("regions", Value::Array(regions))];
        if let Some(fields) = &self.fields {
            let arr: Vec<Value> = fields
                .iter()
                .map(|f| {
                    let mut e = vec![("r", uint(f.r)), ("c", uint(f.c)), ("n", uint(f.n))];
                    if let Some(k) = &f.kind {
                        e.push(("kind", text(k.clone())));
                    }
                    Value::Map(
                        e.into_iter()
                            .map(|(k, v)| (Value::Text(k.into()), v))
                            .collect(),
                    )
                })
                .collect();
            entries.push(("fields", Value::Array(arr)));
        }
        Ok(cbor::encode_map(&entries)?)
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        let seq = get_u64(map, "seq").ok_or(MsgError::Missing("seq"))?;
        let regions = match map.get("regions") {
            Some(Value::Array(arr)) => arr.iter().filter_map(|v| parse_region(v).ok()).collect(),
            _ => Vec::new(),
        };
        let fields = match map.get("fields") {
            Some(Value::Array(arr)) => {
                Some(arr.iter().filter_map(|v| parse_field(v).ok()).collect())
            }
            _ => None,
        };
        Ok(Self {
            seq,
            regions,
            fields,
        })
    }
}

fn parse_region(v: &Value) -> Result<RegionMsg, MsgError> {
    let Value::Map(pairs) = v else {
        return Err(MsgError::Invalid("region"));
    };
    let mut m = BTreeMap::new();
    for (k, val) in pairs {
        if let Value::Text(t) = k {
            m.insert(t.clone(), val.clone());
        }
    }
    Ok(RegionMsg {
        r: get_u64(&m, "r").ok_or(MsgError::Missing("r"))?,
        c: get_u64(&m, "c").ok_or(MsgError::Missing("c"))?,
        n: get_u64(&m, "n").ok_or(MsgError::Missing("n"))?,
        ref_id: get_text(&m, "ref").ok_or(MsgError::Missing("ref"))?,
        label: get_text(&m, "label"),
        kind: get_text(&m, "kind"),
    })
}

fn parse_field(v: &Value) -> Result<RefFieldMsg, MsgError> {
    let Value::Map(pairs) = v else {
        return Err(MsgError::Invalid("field"));
    };
    let mut m = BTreeMap::new();
    for (k, val) in pairs {
        if let Value::Text(t) = k {
            m.insert(t.clone(), val.clone());
        }
    }
    Ok(RefFieldMsg {
        r: get_u64(&m, "r").ok_or(MsgError::Missing("r"))?,
        c: get_u64(&m, "c").ok_or(MsgError::Missing("c"))?,
        n: get_u64(&m, "n").ok_or(MsgError::Missing("n"))?,
        kind: get_text(&m, "kind"),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RefOpen {
    Region {
        req: u64,
        seq: u64,
        #[serde(rename = "ref")]
        ref_id: String,
    },
    Field {
        req: u64,
        seq: u64,
        field: (u64, u64),
        value: String,
    },
}

impl RefOpen {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        match self {
            RefOpen::Region { req, seq, ref_id } => Ok(cbor::encode_map(&[
                ("req", uint(*req)),
                ("seq", uint(*seq)),
                ("ref", text(ref_id.clone())),
            ])?),
            RefOpen::Field {
                req,
                seq,
                field,
                value,
            } => Ok(cbor::encode_map(&[
                ("req", uint(*req)),
                ("seq", uint(*seq)),
                ("field", Value::Array(vec![uint(field.0), uint(field.1)])),
                ("value", text(value.clone())),
            ])?),
        }
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        let req = get_u64(map, "req").ok_or(MsgError::Missing("req"))?;
        let seq = get_u64(map, "seq").ok_or(MsgError::Missing("seq"))?;
        if let Some(ref_id) = get_text(map, "ref") {
            return Ok(RefOpen::Region { req, seq, ref_id });
        }
        let field = match map.get("field") {
            Some(Value::Array(a)) if a.len() == 2 => {
                let r = match &a[0] {
                    Value::Integer(i) => u64::try_from(*i).ok(),
                    _ => None,
                };
                let c = match &a[1] {
                    Value::Integer(i) => u64::try_from(*i).ok(),
                    _ => None,
                };
                (
                    r.ok_or(MsgError::Invalid("field"))?,
                    c.ok_or(MsgError::Invalid("field"))?,
                )
            }
            _ => return Err(MsgError::Missing("ref/field")),
        };
        let value = get_text(map, "value").ok_or(MsgError::Missing("value"))?;
        Ok(RefOpen::Field {
            req,
            seq,
            field,
            value,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocBegin {
    pub doc: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub req: Option<u64>,
    #[serde(rename = "type")]
    pub media_type: String,
    pub size: u64,
    pub sha256: Vec<u8>,
    pub title: String,
    pub name: String,
    pub acts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_id: Option<String>,
}

impl DocBegin {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        let mut e = vec![
            ("doc", uint(self.doc)),
            ("type", text(self.media_type.clone())),
            ("size", uint(self.size)),
            ("sha256", bytes(self.sha256.clone())),
            ("title", text(self.title.clone())),
            ("name", text(self.name.clone())),
            ("acts", text_array(&self.acts)),
        ];
        if let Some(r) = self.req {
            e.push(("req", uint(r)));
        }
        if let Some(r) = &self.ref_id {
            e.push(("ref", text(r.clone())));
        }
        Ok(cbor::encode_map(&e)?)
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        let sha = get_bytes(map, "sha256").ok_or(MsgError::Missing("sha256"))?;
        if sha.len() != 32 {
            return Err(MsgError::Invalid("sha256"));
        }
        Ok(Self {
            doc: get_u64(map, "doc").ok_or(MsgError::Missing("doc"))?,
            req: get_u64(map, "req"),
            media_type: get_text(map, "type").ok_or(MsgError::Missing("type"))?,
            size: get_u64(map, "size").ok_or(MsgError::Missing("size"))?,
            sha256: sha,
            title: get_text(map, "title").ok_or(MsgError::Missing("title"))?,
            name: get_text(map, "name").ok_or(MsgError::Missing("name"))?,
            acts: get_text_array(map, "acts").unwrap_or_default(),
            ref_id: get_text(map, "ref"),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocChunk {
    pub doc: u64,
    pub off: u64,
    pub data: Vec<u8>,
}

impl DocChunk {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        Ok(cbor::encode_map(&[
            ("doc", uint(self.doc)),
            ("off", uint(self.off)),
            ("data", bytes(self.data.clone())),
        ])?)
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        Ok(Self {
            doc: get_u64(map, "doc").ok_or(MsgError::Missing("doc"))?,
            off: get_u64(map, "off").ok_or(MsgError::Missing("off"))?,
            data: get_bytes(map, "data").ok_or(MsgError::Missing("data"))?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocAck {
    pub doc: u64,
    pub off: u64,
}

impl DocAck {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        Ok(cbor::encode_map(&[
            ("doc", uint(self.doc)),
            ("off", uint(self.off)),
        ])?)
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        Ok(Self {
            doc: get_u64(map, "doc").ok_or(MsgError::Missing("doc"))?,
            off: get_u64(map, "off").ok_or(MsgError::Missing("off"))?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocEnd {
    pub doc: u64,
}

impl DocEnd {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        Ok(cbor::encode_map(&[("doc", uint(self.doc))])?)
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        Ok(Self {
            doc: get_u64(map, "doc").ok_or(MsgError::Missing("doc"))?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocCancel {
    pub doc: u64,
    pub reason: String,
}

impl DocCancel {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        Ok(cbor::encode_map(&[
            ("doc", uint(self.doc)),
            ("reason", text(self.reason.clone())),
        ])?)
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        Ok(Self {
            doc: get_u64(map, "doc").ok_or(MsgError::Missing("doc"))?,
            reason: get_text(map, "reason").ok_or(MsgError::Missing("reason"))?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PanelClear {}

impl PanelClear {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        Ok(cbor::encode_map(&[])?)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionReport {
    pub doc: u64,
    pub act: String,
    pub ok: bool,
}

impl ActionReport {
    fn to_cbor(&self) -> Result<Vec<u8>, MsgError> {
        Ok(cbor::encode_map(&[
            ("doc", uint(self.doc)),
            ("act", text(self.act.clone())),
            ("ok", bool_val(self.ok)),
        ])?)
    }

    fn from_map(map: &BTreeMap<String, Value>) -> Result<Self, MsgError> {
        Ok(Self {
            doc: get_u64(map, "doc").ok_or(MsgError::Missing("doc"))?,
            act: get_text(map, "act").ok_or(MsgError::Missing("act"))?,
            ok: get_bool(map, "ok").ok_or(MsgError::Missing("ok"))?,
        })
    }
}
