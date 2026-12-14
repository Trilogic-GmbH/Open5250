//! Annex A test vectors from afterglow-spec-0.2.md.

use afterglow::msg::{DocAck, Hello, HelloAck, Message, RefOpen};
use afterglow::msg::{DocBegin, DocChunk, DocEnd, ErrorMsg, RefMapMsg, RegionMsg};
use afterglow::record::{
    build_record, decode_message, encode_message, parse_record, should_ignore_unknown, AgRecord,
};
use afterglow::{sanitize_filename, DocRecv, DocRecvEvent, RefMap};

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).expect(b))
        .collect()
}

#[test]
fn a1_hello_encode_decode() {
    let expected = hex(
        "00 40 AF 01 01 01 00 00 A5 61 76 01 64 63 61 70 73 83 64 64 6F 63 73 65 70 61 6E 65 6C 64 72 65 \
         66 73 65 63 68 75 6E 6B 19 80 00 66 77 69 6E 64 6F 77 08 67 6D 61 78 5F 64 6F 63 1A 01 40 00 00",
    );
    let msg = Message::Hello(Hello {
        v: 1,
        caps: vec!["docs".into(), "panel".into(), "refs".into()],
        chunk: 32768,
        window: 8,
        max_doc: 20_971_520,
        report: None,
    });
    let bytes = encode_message(&msg).expect("encode");
    assert_eq!(bytes, expected, "encode mismatch");
    let decoded = decode_message(&expected).expect("decode");
    assert_eq!(decoded, msg);
}

#[test]
fn a2_hello_ack() {
    let expected = hex(
        "00 59 AF 01 01 02 00 00 A3 64 63 61 70 73 83 64 64 6F 63 73 65 70 61 6E 65 6C 64 72 65 66 73 66 \
         61 63 63 65 70 74 83 6F 61 70 70 6C 69 63 61 74 69 6F 6E 2F 70 64 66 6A 69 6D 61 67 65 2F 6A 70 \
         65 67 69 69 6D 61 67 65 2F 70 6E 67 67 6D 61 78 5F 64 6F 63 1A 03 20 00 00",
    );
    let msg = Message::HelloAck(HelloAck {
        caps: vec!["docs".into(), "panel".into(), "refs".into()],
        accept: vec![
            "application/pdf".into(),
            "image/jpeg".into(),
            "image/png".into(),
        ],
        max_doc: 52_428_800,
    });
    let bytes = encode_message(&msg).expect("encode");
    assert_eq!(bytes, expected);
    assert_eq!(decode_message(&expected).unwrap(), msg);
}

#[test]
fn a3_ref_open() {
    let expected = hex(
        "00 30 AF 01 01 21 00 00 A3 63 72 65 66 77 65 78 3A 69 6E 76 6F 69 63 65 2F 52 45 2D 32 30 32 36 \
         2D 30 38 31 35 63 72 65 71 07 63 73 65 71 18 2A",
    );
    let msg = Message::RefOpen(RefOpen::Region {
        req: 7,
        seq: 42,
        ref_id: "ex:invoice/RE-2026-0815".into(),
    });
    let bytes = encode_message(&msg).unwrap();
    assert_eq!(bytes, expected);
    assert_eq!(decode_message(&expected).unwrap(), msg);
}

#[test]
fn a4_doc_ack() {
    let expected = hex("00 15 AF 01 01 32 00 00 A2 63 64 6F 63 03 63 6F 66 66 19 80 00");
    let msg = Message::DocAck(DocAck { doc: 3, off: 32768 });
    assert_eq!(encode_message(&msg).unwrap(), expected);
    assert_eq!(decode_message(&expected).unwrap(), msg);
}

#[test]
fn a5_1_unknown_noncritical_ignored() {
    let rec = build_record(0x7A, false, &[]).unwrap();
    let parsed = parse_record(&rec).unwrap();
    assert!(should_ignore_unknown(&parsed));
}

#[test]
fn a5_2_unknown_critical_error() {
    let rec = AgRecord {
        msg_type: 0x7A,
        critical: true,
        payload: vec![],
    };
    assert!(afterglow::record::is_unknown_critical(&rec));
    let err = ErrorMsg::unsupported_critical();
    assert_eq!(err.code, 1);
}

#[test]
fn a5_3_hello_extra_key() {
    // Manually append is hard; decode a HELLO with x-test via ciborium map that includes extra.
    // Encode standard HELLO then decode — x-test ignored on decode path when present in map.
    use ciborium::value::Value;
    use std::collections::BTreeMap;
    let mut map: BTreeMap<String, Value> = BTreeMap::new();
    map.insert("v".into(), Value::Integer(1.into()));
    map.insert(
        "caps".into(),
        Value::Array(vec![
            Value::Text("docs".into()),
            Value::Text("panel".into()),
            Value::Text("refs".into()),
        ]),
    );
    map.insert("chunk".into(), Value::Integer(32768.into()));
    map.insert("window".into(), Value::Integer(8.into()));
    map.insert("max_doc".into(), Value::Integer(20971520.into()));
    map.insert("x-test".into(), Value::Bool(true));
    let payload = afterglow::cbor::encode_map(
        &map.iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let rec = build_record(0x01, false, &payload).unwrap();
    match decode_message(&rec).unwrap() {
        Message::Hello(h) => {
            assert_eq!(h.v, 1);
            assert_eq!(h.chunk, 32768);
        }
        _ => panic!("expected hello"),
    }
}

#[test]
fn a5_4_chunk_gap_cancels() {
    let mut recv = DocRecv::new(1_000_000);
    let data = vec![1u8; 100];
    let sha = {
        use sha2::{Digest, Sha256};
        Sha256::digest(&data).to_vec()
    };
    let begin = DocBegin {
        doc: 1,
        req: Some(1),
        media_type: "application/pdf".into(),
        size: 100,
        sha256: sha,
        title: "t".into(),
        name: "t.pdf".into(),
        acts: vec![],
        ref_id: None,
    };
    recv.on_begin(begin);
    let ev = recv.on_chunk(DocChunk {
        doc: 1,
        off: 10, // gap
        data: vec![1, 2, 3],
    });
    assert!(ev.iter().any(|e| matches!(
        e,
        DocRecvEvent::Outbound(Message::DocCancel(c)) if c.reason == "error"
    )));
}

#[test]
fn a5_5_bad_checksum() {
    let mut recv = DocRecv::new(1_000_000);
    let data = vec![9u8; 4];
    let begin = DocBegin {
        doc: 2,
        req: None,
        media_type: "image/png".into(),
        size: 4,
        sha256: vec![0u8; 32],
        title: "t".into(),
        name: "t.png".into(),
        acts: vec![],
        ref_id: None,
    };
    recv.on_begin(begin);
    for e in recv.on_chunk(DocChunk {
        doc: 2,
        off: 0,
        data: data.clone(),
    }) {
        let _ = e;
    }
    let ev = recv.on_end(DocEnd { doc: 2 });
    assert!(ev.iter().any(|e| matches!(
        e,
        DocRecvEvent::Outbound(Message::Error(err)) if err.code == 10
    )));
}

#[test]
fn a5_6_overlap_regions() {
    let msg = RefMapMsg {
        seq: 1,
        regions: vec![
            RegionMsg {
                r: 8,
                c: 5,
                n: 10,
                ref_id: "a".into(),
                label: None,
                kind: None,
            },
            RegionMsg {
                r: 8,
                c: 8,
                n: 4,
                ref_id: "b".into(),
                label: None,
                kind: None,
            },
            RegionMsg {
                r: 10,
                c: 1,
                n: 3,
                ref_id: "c".into(),
                label: None,
                kind: None,
            },
        ],
        fields: None,
    };
    let (map, w) = RefMap::validate(&msg);
    assert!(!w.is_empty());
    assert_eq!(map.regions.len(), 2);
}

#[test]
fn a5_7_8_filenames() {
    assert_eq!(
        sanitize_filename(r"..\..\Windows\CON.pdf", "application/pdf"),
        "WindowsCON.pdf"
    );
    assert_eq!(
        sanitize_filename("con.pdf", "application/pdf"),
        "dokument.pdf"
    );
}

#[test]
fn roundtrip_proptest_smoke() {
    use proptest::prelude::*;
    proptest::proptest!(|(bytes in prop::collection::vec(any::<u8>(), 0..200))| {
        let _ = parse_record(&bytes);
    });
}
