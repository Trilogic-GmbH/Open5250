//! Capability negotiation helpers.

use crate::msg::{Hello, HelloAck};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Caps {
    pub docs: bool,
    pub refs: bool,
    pub panel: bool,
}

impl Caps {
    pub fn from_list(list: &[String]) -> Self {
        let mut c = Caps::default();
        for s in list {
            match s.as_str() {
                "docs" => c.docs = true,
                "refs" => c.refs = true,
                "panel" => c.panel = true,
                _ => {}
            }
        }
        c.normalize()
    }

    pub fn to_list(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.docs {
            v.push("docs".into());
        }
        if self.panel {
            v.push("panel".into());
        }
        if self.refs {
            v.push("refs".into());
        }
        v
    }

    /// Drop caps whose prerequisites are missing (spec §3.2).
    pub fn normalize(mut self) -> Self {
        if !self.docs {
            self.refs = false;
            self.panel = false;
        }
        self
    }

    pub fn intersect(&self, other: &Caps) -> Caps {
        Caps {
            docs: self.docs && other.docs,
            refs: self.refs && other.refs,
            panel: self.panel && other.panel,
        }
        .normalize()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Negotiated {
    pub version: u64,
    pub caps: Caps,
    pub chunk: u64,
    pub window: u64,
    pub max_doc: u64,
    pub report: bool,
    pub accept: Vec<String>,
}

impl Negotiated {
    pub fn from_hello_exchange(hello: &Hello, ack: &HelloAck) -> Self {
        let server = Caps::from_list(&hello.caps);
        let client = Caps::from_list(&ack.caps);
        let caps = server.intersect(&client);
        let max_doc = hello.max_doc.min(ack.max_doc);
        Self {
            version: hello.v,
            caps,
            chunk: hello.chunk.clamp(1024, 60_000),
            window: hello.window.clamp(1, 64),
            max_doc,
            report: hello.report.unwrap_or(false),
            accept: ack.accept.clone(),
        }
    }
}

/// Client ENV vars for NEW-ENVIRON.
pub const AGVERSION: &str = "1";
pub const AGCAPS: &str = "docs,refs,panel";
