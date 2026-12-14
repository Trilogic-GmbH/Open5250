//! Client document receive state machine (spec §7).

use sha2::{Digest, Sha256};

use crate::msg::{DocAck, DocBegin, DocCancel, DocChunk, DocEnd, ErrorMsg, Message};

#[derive(Debug, Clone)]
pub struct ReceivedDocument {
    pub doc: u64,
    pub req: Option<u64>,
    pub media_type: String,
    pub title: String,
    pub name: String,
    pub acts: Vec<String>,
    pub ref_id: Option<String>,
    pub sha256: [u8; 32],
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum DocRecvEvent {
    /// Send this message to the server.
    Outbound(Message),
    /// Document complete and checksum ok.
    Complete(ReceivedDocument),
    /// Progress update (received, total).
    Progress { doc: u64, received: u64, total: u64 },
    /// Soft ignore (unknown/cancel already handled).
    Ignored,
}

struct Inflight {
    begin: DocBegin,
    buf: Vec<u8>,
    expected_off: u64,
}

/// Client-side receiver: at most two concurrent documents.
pub struct DocRecv {
    max_doc: u64,
    inflight: Vec<Inflight>,
    cache: Vec<([u8; 32], ReceivedDocument)>,
    cache_bytes: usize,
}

impl DocRecv {
    pub fn new(max_doc: u64) -> Self {
        Self {
            max_doc,
            inflight: Vec::new(),
            cache: Vec::new(),
            cache_bytes: 0,
        }
    }

    pub fn clear_session(&mut self) {
        self.inflight.clear();
        self.cache.clear();
        self.cache_bytes = 0;
    }

    pub fn on_begin(&mut self, begin: DocBegin) -> Vec<DocRecvEvent> {
        if begin.size == 0 || begin.size > self.max_doc {
            return vec![DocRecvEvent::Outbound(Message::Error(ErrorMsg {
                code: 5,
                req: begin.req,
                doc: Some(begin.doc),
                msg: Some("document too large".into()),
            }))];
        }
        if begin.sha256.len() != 32 {
            return vec![DocRecvEvent::Outbound(Message::Error(ErrorMsg {
                code: 2,
                req: begin.req,
                doc: Some(begin.doc),
                msg: Some("bad sha256".into()),
            }))];
        }
        let mut sha = [0u8; 32];
        sha.copy_from_slice(&begin.sha256);

        self.inflight.retain(|i| i.begin.doc != begin.doc);
        // Cache hit
        if let Some((_, doc)) = self
            .cache
            .iter()
            .find(|(s, doc)| *s == sha && doc.bytes.len() as u64 == begin.size)
        {
            let mut cached = doc.clone();
            cached.doc = begin.doc;
            cached.req = begin.req;
            cached.media_type = begin.media_type;
            cached.title = begin.title;
            cached.name = begin.name;
            cached.acts = begin.acts;
            cached.ref_id = begin.ref_id;
            return vec![
                DocRecvEvent::Outbound(Message::DocCancel(DocCancel {
                    doc: begin.doc,
                    reason: "cached".into(),
                })),
                DocRecvEvent::Complete(cached),
            ];
        }

        if self.inflight.len() >= 2 {
            return vec![DocRecvEvent::Outbound(Message::Error(ErrorMsg {
                code: 8,
                req: begin.req,
                doc: Some(begin.doc),
                msg: Some("busy".into()),
            }))];
        }

        self.inflight.push(Inflight {
            begin,
            buf: Vec::new(),
            expected_off: 0,
        });
        vec![DocRecvEvent::Ignored]
    }

    pub fn on_chunk(&mut self, chunk: DocChunk) -> Vec<DocRecvEvent> {
        let Some(idx) = self.inflight.iter().position(|i| i.begin.doc == chunk.doc) else {
            return vec![DocRecvEvent::Ignored];
        };
        if chunk.data.is_empty() {
            return vec![DocRecvEvent::Ignored];
        }
        if chunk.off != self.inflight[idx].expected_off
            || chunk.data.len() as u64 > self.inflight[idx].begin.size.saturating_sub(chunk.off)
        {
            let doc = chunk.doc;
            self.inflight.remove(idx);
            return vec![DocRecvEvent::Outbound(Message::DocCancel(DocCancel {
                doc,
                reason: "error".into(),
            }))];
        }
        self.inflight[idx].buf.extend_from_slice(&chunk.data);
        self.inflight[idx].expected_off += chunk.data.len() as u64;
        let received = self.inflight[idx].expected_off;
        let total = self.inflight[idx].begin.size;
        let ack = DocAck {
            doc: chunk.doc,
            off: received,
        };
        vec![
            DocRecvEvent::Progress {
                doc: chunk.doc,
                received,
                total,
            },
            DocRecvEvent::Outbound(Message::DocAck(ack)),
        ]
    }

    pub fn on_end(&mut self, end: DocEnd) -> Vec<DocRecvEvent> {
        let Some(idx) = self.inflight.iter().position(|i| i.begin.doc == end.doc) else {
            return vec![DocRecvEvent::Ignored];
        };
        let inflight = self.inflight.remove(idx);
        if inflight.buf.len() as u64 != inflight.begin.size {
            return vec![DocRecvEvent::Outbound(Message::DocCancel(DocCancel {
                doc: end.doc,
                reason: "error".into(),
            }))];
        }
        let digest = Sha256::digest(&inflight.buf);
        let mut sha = [0u8; 32];
        sha.copy_from_slice(&inflight.begin.sha256);
        if digest.as_slice() != sha {
            return vec![DocRecvEvent::Outbound(Message::Error(ErrorMsg::integrity(
                end.doc,
            )))];
        }
        let doc = ReceivedDocument {
            doc: inflight.begin.doc,
            req: inflight.begin.req,
            media_type: inflight.begin.media_type,
            title: inflight.begin.title,
            name: inflight.begin.name,
            acts: inflight.begin.acts,
            ref_id: inflight.begin.ref_id,
            sha256: sha,
            bytes: inflight.buf,
        };
        self.insert_cache(doc.clone());
        vec![DocRecvEvent::Complete(doc)]
    }

    pub fn on_cancel(&mut self, cancel: DocCancel) -> Vec<DocRecvEvent> {
        self.inflight.retain(|i| i.begin.doc != cancel.doc);
        vec![DocRecvEvent::Ignored]
    }

    pub fn cancel(&mut self, doc: u64, reason: &str) -> Message {
        self.inflight.retain(|i| i.begin.doc != doc);
        Message::DocCancel(DocCancel {
            doc,
            reason: reason.into(),
        })
    }

    fn insert_cache(&mut self, doc: ReceivedDocument) {
        const MAX_CACHE: usize = 100 * 1024 * 1024;
        let n = doc.bytes.len();
        while self.cache_bytes + n > MAX_CACHE && !self.cache.is_empty() {
            if let Some((_, old)) = self.cache.first() {
                self.cache_bytes = self.cache_bytes.saturating_sub(old.bytes.len());
            }
            self.cache.remove(0);
        }
        self.cache_bytes += n;
        self.cache.push((doc.sha256, doc));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn begin() -> DocBegin {
        DocBegin {
            doc: 1,
            req: None,
            media_type: "image/png".into(),
            size: 1,
            sha256: Sha256::digest([7]).to_vec(),
            title: "first".into(),
            name: "one.png".into(),
            acts: vec!["save".into()],
            ref_id: Some("one".into()),
        }
    }

    #[test]
    fn oversized_chunk_cancels_transfer() {
        let mut recv = DocRecv::new(1024);
        recv.on_begin(begin());
        let reply = recv.on_chunk(DocChunk {
            doc: 1,
            off: 0,
            data: vec![7, 8],
        });
        assert!(matches!(
            reply.as_slice(),
            [DocRecvEvent::Outbound(Message::DocCancel(_))]
        ));
        assert!(recv.inflight.is_empty());
    }

    #[test]
    fn cache_reuses_bytes_only() {
        let mut recv = DocRecv::new(1024);
        recv.on_begin(begin());
        recv.on_chunk(DocChunk {
            doc: 1,
            off: 0,
            data: vec![7],
        });
        recv.on_end(DocEnd { doc: 1 });
        let reply = recv.on_begin(DocBegin {
            doc: 2,
            title: "second".into(),
            acts: vec![],
            ref_id: None,
            ..begin()
        });
        let Some(DocRecvEvent::Complete(doc)) = reply.last() else {
            panic!("expected cache hit")
        };
        assert_eq!(doc.title, "second");
        assert_eq!(doc.bytes, [7]);
        assert!(doc.acts.is_empty() && doc.ref_id.is_none());
    }
}
