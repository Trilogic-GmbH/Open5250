//! Afterglow client session (negotiate + document receive + panel model).

use afterglow::msg::{HelloAck, Message};
use afterglow::negotiate::{Caps, Negotiated};
use afterglow::record::encode_message;
use afterglow::refs::RefMap;
use afterglow::{DocRecv, DocRecvEvent, ReceivedDocument};
use proto5250::{escape_iacs, EOR_CMD, IAC};
use tracing::{info, warn};

/// Panel / chrome text depending on negotiation.
pub fn panel_placeholder(enabled: bool) -> &'static str {
    if enabled {
        "Afterglow – Panel"
    } else {
        "Panel – Afterglow aus (Erweitert-Menü)"
    }
}

#[derive(Debug, Clone)]
pub struct PanelDoc {
    pub title: String,
    pub subtitle: Option<String>,
    pub media_type: String,
    pub acts: Vec<String>,
    pub bytes: Vec<u8>,
    pub page: usize,
    pub page_count: usize,
    pub zoom: f32,
    /// RGBA preview of current page/image (panel width).
    pub raster: Option<Raster>,
    /// Cache key: (page, zoom*1000, max_w)
    pub raster_key: Option<(usize, u32, u32)>,
}

#[derive(Debug, Clone)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Default)]
pub struct AfterglowClient {
    pub negotiated: Option<Negotiated>,
    pub ref_map: Option<RefMap>,
    pub recv: Option<DocRecv>,
    pub panel_doc: Option<PanelDoc>,
    pub transfer: Option<(u64, u64)>, // received, total
    pub error: Option<String>,
    pub next_req: u64,
}

impl AfterglowClient {
    pub fn active(&self) -> bool {
        self.negotiated
            .as_ref()
            .map(|n| n.caps.docs)
            .unwrap_or(false)
    }

    pub fn panel_cap(&self) -> bool {
        self.negotiated
            .as_ref()
            .map(|n| n.caps.panel)
            .unwrap_or(false)
    }

    pub fn on_logical(&mut self, buf: &[u8]) -> Vec<Vec<u8>> {
        let msg = match afterglow::record::decode_message(buf) {
            Ok(m) => m,
            Err(_) => {
                warn!("bad Afterglow record");
                return Vec::new();
            }
        };
        self.on_message(msg)
    }

    pub fn on_message(&mut self, msg: Message) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        match msg {
            Message::Hello(hello) => {
                self.clear_on_disconnect();
                if hello.v != 1 {
                    return out;
                }
                let ack = HelloAck {
                    caps: Caps {
                        docs: true,
                        refs: true,
                        panel: true,
                    }
                    .to_list(),
                    accept: vec![
                        "application/pdf".into(),
                        "image/png".into(),
                        "image/jpeg".into(),
                        "image/webp".into(),
                    ],
                    max_doc: 50 * 1024 * 1024,
                };
                let neg = Negotiated::from_hello_exchange(&hello, &ack);
                self.recv = Some(DocRecv::new(neg.max_doc));
                self.negotiated = Some(neg);
                info!("Afterglow HELLO → HELLO_ACK");
                if let Ok(logical) = encode_message(&Message::HelloAck(ack)) {
                    out.push(to_wire(&logical));
                }
            }
            Message::RefMap(m) => {
                if !self.negotiated.as_ref().is_some_and(|n| n.caps.refs) {
                    return out;
                }
                let (map, warnings) = RefMap::validate(&m);
                for w in warnings {
                    warn!(%w.message, "REF_MAP warning");
                }
                self.ref_map = Some(map);
            }
            Message::DocBegin(b) => {
                if !self
                    .negotiated
                    .as_ref()
                    .is_some_and(|n| n.caps.docs && n.accept.contains(&b.media_type))
                {
                    return out;
                }
                if let Some(recv) = self.recv.as_mut() {
                    for ev in recv.on_begin(b) {
                        self.apply_recv_event(ev, &mut out);
                    }
                }
            }
            Message::DocChunk(c) => {
                if let Some(recv) = self.recv.as_mut() {
                    for ev in recv.on_chunk(c) {
                        self.apply_recv_event(ev, &mut out);
                    }
                }
            }
            Message::DocEnd(e) => {
                if let Some(recv) = self.recv.as_mut() {
                    for ev in recv.on_end(e) {
                        self.apply_recv_event(ev, &mut out);
                    }
                }
            }
            Message::DocCancel(c) => {
                if let Some(recv) = self.recv.as_mut() {
                    let _ = recv.on_cancel(c);
                }
                self.transfer = None;
            }
            Message::PanelClear(_) => {
                self.panel_doc = None;
                self.error = None;
                self.transfer = None;
            }
            Message::Error(e) => {
                self.error = Some(e.msg.unwrap_or_else(|| format!("Fehler {}", e.code)));
                self.transfer = None;
            }
            Message::Unknown { msg_type, critical } => {
                if critical {
                    if let Ok(logical) = encode_message(&Message::Error(
                        afterglow::msg::ErrorMsg::unsupported_critical(),
                    )) {
                        out.push(to_wire(&logical));
                    }
                } else {
                    debug_ignore(msg_type);
                }
            }
            _ => {
                warn!("unexpected Afterglow message on client");
            }
        }
        out
    }

    fn apply_recv_event(&mut self, ev: DocRecvEvent, out: &mut Vec<Vec<u8>>) {
        match ev {
            DocRecvEvent::Outbound(m) => {
                if let Ok(logical) = encode_message(&m) {
                    out.push(to_wire(&logical));
                }
            }
            DocRecvEvent::Progress {
                received, total, ..
            } => {
                self.transfer = Some((received, total));
            }
            DocRecvEvent::Complete(doc) => {
                self.transfer = None;
                self.error = None;
                self.panel_doc = Some(document_to_panel(doc));
            }
            DocRecvEvent::Ignored => {}
        }
    }

    /// F2 at cursor: REF_OPEN or toggle panel visibility intent (returns wire + whether panel should toggle).
    pub fn on_display_key(
        &mut self,
        cursor_row: u16,
        cursor_col: u16,
        field_value: Option<String>,
    ) -> (Vec<Vec<u8>>, bool) {
        if !self.panel_cap() {
            return (Vec::new(), false);
        }
        let Some(map) = &self.ref_map else {
            return (Vec::new(), true); // toggle panel
        };
        use afterglow::msg::RefOpen;
        use afterglow::refs::Hit;
        match map.hit(cursor_row, cursor_col) {
            Some(Hit::Region(r)) => {
                self.next_req += 1;
                let open = RefOpen::Region {
                    req: self.next_req,
                    seq: map.seq,
                    ref_id: r.ref_id,
                };
                match encode_message(&Message::RefOpen(open)) {
                    Ok(logical) => (vec![to_wire(&logical)], false),
                    Err(_) => (Vec::new(), false),
                }
            }
            Some(Hit::Field(f)) => {
                let value = field_value.unwrap_or_default();
                if value.trim().is_empty() {
                    return (Vec::new(), true);
                }
                self.next_req += 1;
                let open = RefOpen::Field {
                    req: self.next_req,
                    seq: map.seq,
                    field: (f.row as u64, f.col as u64),
                    value: value.trim().to_string(),
                };
                match encode_message(&Message::RefOpen(open)) {
                    Ok(logical) => (vec![to_wire(&logical)], false),
                    Err(_) => (Vec::new(), false),
                }
            }
            None => (Vec::new(), true),
        }
    }

    pub fn clear_on_disconnect(&mut self) {
        if let Some(r) = self.recv.as_mut() {
            r.clear_session();
        }
        self.negotiated = None;
        self.ref_map = None;
        self.panel_doc = None;
        self.transfer = None;
        self.error = None;
        self.recv = None;
    }
}

fn document_to_panel(doc: ReceivedDocument) -> PanelDoc {
    PanelDoc {
        title: doc.title,
        subtitle: doc.ref_id,
        media_type: doc.media_type,
        acts: doc.acts,
        bytes: doc.bytes,
        page: 0,
        page_count: 1,
        zoom: 1.0,
        raster: None,
        raster_key: None,
    }
}

impl AfterglowClient {
    pub fn f2_hint_at(&self, row: u16, col: u16) -> Option<String> {
        let map = self.ref_map.as_ref()?;
        match map.hit(row, col) {
            Some(afterglow::refs::Hit::Region(r)) => {
                Some(format!("F2: {}", r.label.unwrap_or(r.ref_id)))
            }
            Some(afterglow::refs::Hit::Field(_)) => Some("F2: Beleg öffnen".into()),
            None => None,
        }
    }

    pub fn page_delta(&mut self, delta: i32) -> bool {
        let Some(doc) = self.panel_doc.as_mut() else {
            return false;
        };
        let max = doc.page_count.saturating_sub(1);
        let next = (doc.page as i32 + delta).clamp(0, max as i32) as usize;
        if next == doc.page {
            return false;
        }
        doc.page = next;
        doc.raster = None;
        doc.raster_key = None;
        true
    }

    pub fn zoom_delta(&mut self, factor: f32) -> bool {
        let Some(doc) = self.panel_doc.as_mut() else {
            return false;
        };
        let next = (doc.zoom * factor).clamp(0.25, 4.0);
        if (next - doc.zoom).abs() < 0.01 {
            return false;
        }
        doc.zoom = next;
        doc.raster = None;
        doc.raster_key = None;
        true
    }
}

fn to_wire(logical: &[u8]) -> Vec<u8> {
    let mut wire = escape_iacs(logical);
    wire.push(IAC);
    wire.push(EOR_CMD);
    wire
}

fn debug_ignore(msg_type: u8) {
    tracing::debug!(msg_type, "ignored unknown Afterglow message");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AfterglowConfig;

    #[test]
    fn default_disabled() {
        let cfg = AfterglowConfig::default();
        assert!(!cfg.enabled);
        assert!(panel_placeholder(false).contains("aus"));
    }

    #[test]
    fn env_constants() {
        assert_eq!(afterglow::negotiate::AGVERSION, "1");
        assert!(afterglow::negotiate::AGCAPS.contains("docs"));
    }
}
