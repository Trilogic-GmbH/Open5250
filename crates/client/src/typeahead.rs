//! Type-ahead buffer for keys pressed while the keyboard is locked (K-020).

use crate::input::KeyEvent;

const DEFAULT_CAPACITY: usize = 256;

#[derive(Debug, Clone)]
pub struct TypeAhead {
    buf: Vec<KeyEvent>,
    capacity: usize,
    discarded_on_error: bool,
}

impl Default for TypeAhead {
    fn default() -> Self {
        Self::new(DEFAULT_CAPACITY)
    }
}

impl TypeAhead {
    pub fn new(capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity.min(4096)),
            capacity: capacity.max(1),
            discarded_on_error: false,
        }
    }

    pub fn push(&mut self, key: KeyEvent) -> bool {
        // Never buffer local chrome keys.
        if matches!(
            key,
            KeyEvent::AltP
                | KeyEvent::AltEnter
                | KeyEvent::CtrlShiftR
                | KeyEvent::CtrlC
                | KeyEvent::CtrlV
        ) {
            return false;
        }
        if self.buf.len() >= self.capacity {
            return false;
        }
        self.buf.push(key);
        true
    }

    pub fn pop_front(&mut self) -> Option<KeyEvent> {
        if self.buf.is_empty() {
            None
        } else {
            Some(self.buf.remove(0))
        }
    }

    /// K-021: discard on Write Error Code / error state.
    pub fn discard_on_error(&mut self) {
        self.buf.clear();
        self.discarded_on_error = true;
    }

    pub fn take_discarded_flag(&mut self) -> bool {
        let f = self.discarded_on_error;
        self.discarded_on_error = false;
        f
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn fifo_order() {
        let mut t = TypeAhead::new(8);
        t.push(KeyEvent::Char('a'));
        t.push(KeyEvent::Char('b'));
        t.push(KeyEvent::Enter);
        assert_eq!(t.pop_front(), Some(KeyEvent::Char('a')));
        assert_eq!(t.pop_front(), Some(KeyEvent::Char('b')));
        assert_eq!(t.pop_front(), Some(KeyEvent::Enter));
        assert_eq!(t.pop_front(), None);
    }

    #[test]
    fn capacity_respected() {
        let mut t = TypeAhead::new(2);
        assert!(t.push(KeyEvent::Char('1')));
        assert!(t.push(KeyEvent::Char('2')));
        assert!(!t.push(KeyEvent::Char('3')));
        assert_eq!(t.pop_front(), Some(KeyEvent::Char('1')));
        assert_eq!(t.pop_front(), Some(KeyEvent::Char('2')));
        assert_eq!(t.pop_front(), None);
    }

    #[test]
    fn discard_clears() {
        let mut t = TypeAhead::new(8);
        t.push(KeyEvent::Char('x'));
        t.discard_on_error();
        assert_eq!(t.pop_front(), None);
        assert!(t.take_discarded_flag());
        assert!(!t.take_discarded_flag());
    }

    proptest! {
        #[test]
        fn random_sequences_preserve_order(keys in prop::collection::vec(any_key(), 0..64)) {
            let mut t = TypeAhead::new(256);
            let mut expected = Vec::new();
            for k in keys {
                if t.push(k) {
                    expected.push(k);
                }
            }
            let mut got = Vec::new();
            while let Some(k) = t.pop_front() {
                got.push(k);
            }
            prop_assert_eq!(got, expected);
        }
    }

    fn any_key() -> impl Strategy<Value = KeyEvent> {
        prop_oneof![
            any::<char>()
                .prop_filter("printable", |c| !c.is_control())
                .prop_map(KeyEvent::Char),
            Just(KeyEvent::Enter),
            Just(KeyEvent::Tab),
            Just(KeyEvent::Backspace),
            Just(KeyEvent::Left),
            Just(KeyEvent::Right),
            (1u8..13u8).prop_map(|n| KeyEvent::Function { n, shift: false }),
        ]
    }
}
