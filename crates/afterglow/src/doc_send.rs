//! Server document send state machine with windowing (spec §7).

use sha2::{Digest, Sha256};

use crate::msg::{DocAck, DocBegin, DocCancel, DocChunk, DocEnd, Message};

#[derive(Debug, Clone)]
pub enum DocSendEvent {
    Outbound(Message),
    Done { doc: u64 },
    Cancelled { doc: u64 },
}

struct Transfer {
    doc: u64,
    data: Vec<u8>,
    next_off: usize,
    acked: usize,
    chunk: usize,
    window: usize,
    in_flight_chunks: usize,
    finished_sending: bool,
}

/// Server sender: splits documents into windowed chunks.
pub struct DocSend {
    next_doc: u64,
    chunk: usize,
    window: usize,
    max_doc: u64,
    active: Vec<Transfer>,
}

impl DocSend {
    pub fn new(chunk: u64, window: u64, max_doc: u64) -> Self {
        Self {
            next_doc: 1,
            chunk: chunk.clamp(1024, 60_000) as usize,
            window: window.clamp(1, 64) as usize,
            max_doc,
            active: Vec::new(),
        }
    }

    pub fn active_count(&self) -> usize {
        self.active.len()
    }

    #[allow(clippy::too_many_arguments)] // Mirrors the DOC_BEGIN wire fields.
    pub fn begin(
        &mut self,
        req: Option<u64>,
        media_type: &str,
        title: &str,
        name: &str,
        acts: Vec<String>,
        ref_id: Option<String>,
        data: Vec<u8>,
    ) -> Result<Vec<DocSendEvent>, &'static str> {
        if data.is_empty() || data.len() as u64 > self.max_doc {
            return Err("size");
        }
        if self.active.len() >= 2 {
            return Err("busy");
        }
        let doc = self.next_doc;
        self.next_doc += 1;
        let sha = Sha256::digest(&data);
        let begin = DocBegin {
            doc,
            req,
            media_type: media_type.into(),
            size: data.len() as u64,
            sha256: sha.to_vec(),
            title: title.chars().take(120).collect(),
            name: name.chars().take(120).collect(),
            acts,
            ref_id,
        };
        self.active.push(Transfer {
            doc,
            data,
            next_off: 0,
            acked: 0,
            chunk: self.chunk,
            window: self.window,
            in_flight_chunks: 0,
            finished_sending: false,
        });
        let mut ev = vec![DocSendEvent::Outbound(Message::DocBegin(begin))];
        ev.extend(self.pump(doc));
        Ok(ev)
    }

    pub fn on_ack(&mut self, ack: DocAck) -> Vec<DocSendEvent> {
        let Some(t) = self.active.iter_mut().find(|t| t.doc == ack.doc) else {
            return Vec::new();
        };
        let off = ack.off as usize;
        if off > t.acked {
            let advanced = off - t.acked;
            // Approximate chunks released
            while t.in_flight_chunks > 0 && t.acked < off {
                t.in_flight_chunks -= 1;
                t.acked = (t.acked + t.chunk).min(off);
            }
            t.acked = off;
            let _ = advanced;
        }
        let doc = ack.doc;
        let mut ev = self.pump(doc);
        if let Some(t) = self.active.iter().find(|t| t.doc == doc) {
            if t.finished_sending && t.acked >= t.data.len() {
                ev.push(DocSendEvent::Outbound(Message::DocEnd(DocEnd { doc })));
                self.active.retain(|t| t.doc != doc);
                ev.push(DocSendEvent::Done { doc });
            }
        }
        ev
    }

    pub fn on_cancel(&mut self, cancel: DocCancel) -> Vec<DocSendEvent> {
        self.active.retain(|t| t.doc != cancel.doc);
        vec![DocSendEvent::Cancelled { doc: cancel.doc }]
    }

    /// Emit more chunks while under the window.
    pub fn pump(&mut self, doc: u64) -> Vec<DocSendEvent> {
        let Some(t) = self.active.iter_mut().find(|t| t.doc == doc) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        while t.in_flight_chunks < t.window && t.next_off < t.data.len() {
            let end = (t.next_off + t.chunk).min(t.data.len());
            let slice = t.data[t.next_off..end].to_vec();
            let off = t.next_off as u64;
            t.next_off = end;
            t.in_flight_chunks += 1;
            out.push(DocSendEvent::Outbound(Message::DocChunk(DocChunk {
                doc,
                off,
                data: slice,
            })));
        }
        if t.next_off >= t.data.len() {
            t.finished_sending = true;
            // If everything already acked (tiny doc / eager ack), finish.
            if t.acked >= t.data.len() {
                out.push(DocSendEvent::Outbound(Message::DocEnd(DocEnd { doc })));
                // mark for removal after
            }
        }
        let done = self
            .active
            .iter()
            .any(|t| t.doc == doc && t.finished_sending && t.acked >= t.data.len());
        if done {
            self.active.retain(|t| t.doc != doc);
            out.push(DocSendEvent::Done { doc });
        }
        out
    }

    /// Produce at most one chunk for fairness with 5250 priority.
    pub fn next_chunk_any(&mut self) -> Option<Message> {
        let doc = self.active.first().map(|t| t.doc)?;
        let mut ev = self.pump_one(doc);
        ev.pop()
    }

    fn pump_one(&mut self, doc: u64) -> Vec<Message> {
        let Some(t) = self.active.iter_mut().find(|t| t.doc == doc) else {
            return Vec::new();
        };
        if t.in_flight_chunks >= t.window || t.next_off >= t.data.len() {
            if t.finished_sending && t.acked >= t.data.len() {
                let msg = Message::DocEnd(DocEnd { doc });
                self.active.retain(|t| t.doc != doc);
                return vec![msg];
            }
            return Vec::new();
        }
        let end = (t.next_off + t.chunk).min(t.data.len());
        let slice = t.data[t.next_off..end].to_vec();
        let off = t.next_off as u64;
        t.next_off = end;
        t.in_flight_chunks += 1;
        if t.next_off >= t.data.len() {
            t.finished_sending = true;
        }
        vec![Message::DocChunk(DocChunk {
            doc,
            off,
            data: slice,
        })]
    }
}
