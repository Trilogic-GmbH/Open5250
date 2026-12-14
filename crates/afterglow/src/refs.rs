//! REF_MAP validation and hit testing (spec §5).

use crate::msg::{RefFieldMsg, RefMapMsg, RegionMsg};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    pub row: u16,
    pub col: u16,
    pub len: u16,
    pub ref_id: String,
    pub label: Option<String>,
    pub kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefField {
    pub row: u16,
    pub col: u16,
    pub len: u16,
    pub kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefMap {
    pub seq: u64,
    pub regions: Vec<Region>,
    pub fields: Vec<RefField>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    Region(Region),
    Field(RefField),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub message: String,
}

impl RefMap {
    pub fn from_msg(msg: &RefMapMsg) -> (Self, Vec<Warning>) {
        Self::validate(msg)
    }

    /// Drop overlapping / over-long regions individually; keep the rest.
    pub fn validate(msg: &RefMapMsg) -> (Self, Vec<Warning>) {
        let mut warnings = Vec::new();
        let mut accepted: Vec<Region> = Vec::new();

        for r in &msg.regions {
            if r.n == 0 || r.ref_id.is_empty() || r.ref_id.len() > 256 {
                warnings.push(Warning {
                    message: format!("invalid region at {},{}", r.r, r.c),
                });
                continue;
            }
            if !(1..=132).contains(&r.c) || !(1..=27).contains(&r.r) || r.n > 133 - r.c {
                warnings.push(Warning {
                    message: format!("region exceeds screen bounds at {},{}", r.r, r.c),
                });
                continue;
            }
            let region = Region {
                row: r.r as u16,
                col: r.c as u16,
                len: r.n as u16,
                ref_id: r.ref_id.clone(),
                label: r.label.clone(),
                kind: r.kind.clone(),
            };
            if overlaps_any(&accepted, &region) {
                warnings.push(Warning {
                    message: format!("overlapping region at {},{}", r.r, r.c),
                });
                continue;
            }
            accepted.push(region);
        }

        let fields = msg
            .fields
            .as_ref()
            .map(|fs| {
                fs.iter()
                    .filter_map(|f| {
                        if !(1..=132).contains(&f.c)
                            || !(1..=27).contains(&f.r)
                            || f.n == 0
                            || f.n > 133 - f.c
                        {
                            warnings.push(Warning {
                                message: format!("invalid field at {},{}", f.r, f.c),
                            });
                            return None;
                        }
                        Some(RefField {
                            row: f.r as u16,
                            col: f.c as u16,
                            len: f.n as u16,
                            kind: f.kind.clone(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        (
            RefMap {
                seq: msg.seq,
                regions: accepted,
                fields,
            },
            warnings,
        )
    }

    pub fn hit(&self, row: u16, col: u16) -> Option<Hit> {
        for r in &self.regions {
            if r.row == row && col >= r.col && col < r.col.saturating_add(r.len) {
                return Some(Hit::Region(r.clone()));
            }
        }
        for f in &self.fields {
            if f.row == row && col >= f.col && col < f.col.saturating_add(f.len) {
                return Some(Hit::Field(f.clone()));
            }
        }
        None
    }

    pub fn contains_ref(&self, ref_id: &str) -> bool {
        self.regions.iter().any(|r| r.ref_id == ref_id)
    }

    pub fn to_msg(&self) -> RefMapMsg {
        RefMapMsg {
            seq: self.seq,
            regions: self
                .regions
                .iter()
                .map(|r| RegionMsg {
                    r: r.row as u64,
                    c: r.col as u64,
                    n: r.len as u64,
                    ref_id: r.ref_id.clone(),
                    label: r.label.clone(),
                    kind: r.kind.clone(),
                })
                .collect(),
            fields: if self.fields.is_empty() {
                None
            } else {
                Some(
                    self.fields
                        .iter()
                        .map(|f| RefFieldMsg {
                            r: f.row as u64,
                            c: f.col as u64,
                            n: f.len as u64,
                            kind: f.kind.clone(),
                        })
                        .collect(),
                )
            },
        }
    }
}

fn overlaps_any(existing: &[Region], r: &Region) -> bool {
    existing
        .iter()
        .any(|e| e.row == r.row && ranges_overlap(e.col, e.len, r.col, r.len))
}

fn ranges_overlap(c1: u16, n1: u16, c2: u16, n2: u16) -> bool {
    let a0 = c1;
    let a1 = c1.saturating_add(n1);
    let b0 = c2;
    let b1 = c2.saturating_add(n2);
    a0 < b1 && b0 < a1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msg::RegionMsg;

    #[test]
    fn annex_a5_6_overlap() {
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
                    c: 10,
                    n: 5,
                    ref_id: "b".into(),
                    label: None,
                    kind: None,
                },
                RegionMsg {
                    r: 9,
                    c: 5,
                    n: 4,
                    ref_id: "c".into(),
                    label: None,
                    kind: None,
                },
            ],
            fields: None,
        };
        let (map, warnings) = RefMap::validate(&msg);
        assert_eq!(map.regions.len(), 2); // first + third
        assert!(!warnings.is_empty());
        assert!(map.contains_ref("a"));
        assert!(map.contains_ref("c"));
        assert!(!map.contains_ref("b"));
    }
}
